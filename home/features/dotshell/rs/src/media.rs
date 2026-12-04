// The media player over MPRIS (Media.qml): whatever is playing, else the
// first player. Its own thread and session bus connection; reads again when a
// player comes, goes or changes. Players do not announce their position, so
// while the Music dropdown is open and something plays it is asked once a
// second, as MusicPanel.qml's timer did.
use crate::dbus::{get, prop, Props};
use futures_lite::future::{or, pending};
use futures_lite::StreamExt;
use std::time::{Duration, Instant};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream};

/// What the bar and the Music dropdown show.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Media {
    pub has: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app: String,
    /// Seconds.
    pub length: f64,
    pub position: f64,
}

#[derive(Clone, Debug)]
pub enum Ask {
    /// The Music dropdown opened or closed.
    Watch(bool),
    Toggle,
    Next,
    Previous,
    /// To this fraction of the track.
    Seek(f64),
}

const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";

/// The chosen player and what it allows.
#[derive(Default)]
struct Player {
    bus: String,
    track: Option<OwnedObjectPath>,
    can_toggle: bool,
    can_next: bool,
    can_prev: bool,
    can_seek: bool,
}

fn micros(v: Option<&OwnedValue>) -> Option<f64> {
    let v = v?.try_clone().ok()?;
    if let Ok(x) = i64::try_from(v.try_clone().ok()?) {
        return Some(x as f64);
    }
    if let Ok(x) = u64::try_from(v.try_clone().ok()?) {
        return Some(x as f64);
    }
    if let Ok(x) = i32::try_from(v.try_clone().ok()?) {
        return Some(x as f64);
    }
    f64::try_from(v).ok()
}

async fn read(c: &Connection) -> (Media, Player) {
    let mut out = (Media::default(), Player::default());
    let Ok(m) = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).await else { return out };
    let names: Vec<String> = m.body().deserialize().unwrap_or_default();
    let mut players = vec![];
    for n in names.into_iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        let p: Props = match c.call_method(Some(n.as_str()), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(PLAYER,)).await {
            Ok(m) => m.body().deserialize().unwrap_or_default(),
            Err(_) => continue,
        };
        players.push((n, p));
    }
    let Some(i) = players.iter().position(|(_, p)| prop::<String>(p, "PlaybackStatus").as_deref() == Some("Playing")).or(if players.is_empty() { None } else { Some(0) }) else {
        return out;
    };
    let (bus, p) = &players[i];
    let meta: Props = prop(p, "Metadata").unwrap_or_default();
    let playing = prop::<String>(p, "PlaybackStatus").as_deref() == Some("Playing");
    let artist = prop::<Vec<String>>(&meta, "xesam:artist").map(|a| a.join(", ")).or_else(|| prop::<String>(&meta, "xesam:artist")).unwrap_or_default();
    out.0 = Media {
        has: true,
        playing,
        title: prop::<String>(&meta, "xesam:title").unwrap_or_default(),
        artist,
        album: prop::<String>(&meta, "xesam:album").unwrap_or_default(),
        app: get::<String>(c, bus, PATH, "org.mpris.MediaPlayer2", "Identity").await.unwrap_or_default(),
        length: micros(meta.get("mpris:length")).unwrap_or(0.0) / 1e6,
        position: micros(p.get("Position")).unwrap_or(0.0) / 1e6,
    };
    let can = |k: &str| prop::<bool>(p, k) == Some(true);
    out.1 = Player {
        bus: bus.clone(),
        track: prop::<OwnedObjectPath>(&meta, "mpris:trackid")
            .or_else(|| prop::<String>(&meta, "mpris:trackid").and_then(|s| OwnedObjectPath::try_from(s).ok())),
        can_toggle: if playing { can("CanPause") } else { can("CanPlay") },
        can_next: can("CanGoNext"),
        can_prev: can("CanGoPrevious"),
        can_seek: can("CanSeek"),
    };
    out
}

enum Ev {
    Signal,
    Ask(Ask),
    Tick,
    Gone,
}

/// Starts the media thread. Every change goes to `send`.
pub fn start(send: impl Fn(Media) + Send + 'static) -> async_channel::Sender<Ask> {
    let (tx, rx) = async_channel::unbounded::<Ask>();
    std::thread::spawn(move || {
        futures_lite::future::block_on(async {
            let Ok(c) = Connection::session().await else { return };
            let owners = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus").unwrap()
                .member("NameOwnerChanged").unwrap().arg0ns("org.mpris.MediaPlayer2").unwrap().build();
            // Property changes and Seeked, from any player.
            let player = MatchRule::builder().msg_type(zbus::message::Type::Signal).path(PATH).unwrap().build();
            let (Ok(mut a), Ok(mut b)) = (MessageStream::for_match_rule(owners, &c, Some(64)).await, MessageStream::for_match_rule(player, &c, Some(256)).await) else { return };
            let (mut media, mut pl) = read(&c).await;
            send(media.clone());
            let mut watched = false;
            let mut tick: Option<Instant> = None;
            loop {
                let ev = or(
                    or(
                        or(async { a.next().await.map_or(Ev::Gone, |_| Ev::Signal) }, async { b.next().await.map_or(Ev::Gone, |_| Ev::Signal) }),
                        async { rx.recv().await.map_or(Ev::Gone, Ev::Ask) },
                    ),
                    async {
                        match tick {
                            Some(at) => {
                                async_io::Timer::at(at).await;
                                Ev::Tick
                            }
                            None => pending().await,
                        }
                    },
                )
                .await;
                let before = media.clone();
                match ev {
                    Ev::Gone => return,
                    Ev::Signal => {
                        async_io::Timer::after(Duration::from_millis(150)).await;
                        while futures_lite::future::poll_once(a.next()).await.flatten().is_some() {}
                        while futures_lite::future::poll_once(b.next()).await.flatten().is_some() {}
                        (media, pl) = read(&c).await;
                    }
                    Ev::Tick => {
                        if let Some(us) = get::<i64>(&c, &pl.bus, PATH, PLAYER, "Position").await {
                            media.position = us as f64 / 1e6;
                        }
                    }
                    Ev::Ask(ask) => {
                        let call = |m: &'static str| {
                            let (c, bus) = (c.clone(), pl.bus.clone());
                            async move {
                                let _ = c.call_method(Some(bus.as_str()), PATH, Some(PLAYER), m, &()).await;
                            }
                        };
                        match ask {
                            Ask::Watch(on) => {
                                watched = on;
                                if on && media.has {
                                    (media, pl) = read(&c).await;
                                }
                            }
                            Ask::Toggle if pl.can_toggle => call("PlayPause").await,
                            Ask::Next if pl.can_next => call("Next").await,
                            Ask::Previous if pl.can_prev => call("Previous").await,
                            Ask::Seek(f) if pl.can_seek && media.length > 0.0 => {
                                let to = (f.clamp(0.0, 1.0) * media.length * 1e6) as i64;
                                let r = match &pl.track {
                                    Some(t) => c.call_method(Some(pl.bus.as_str()), PATH, Some(PLAYER), "SetPosition", &(ObjectPath::from(t), to)).await,
                                    None => c.call_method(Some(pl.bus.as_str()), PATH, Some(PLAYER), "Seek", &(to - (media.position * 1e6) as i64,)).await,
                                };
                                if r.is_ok() {
                                    media.position = to as f64 / 1e6;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // The position, once a second while it is seen moving.
                if !(watched && media.playing) {
                    tick = None;
                } else if tick.map_or(true, |t| t <= Instant::now()) {
                    tick = Some(Instant::now() + Duration::from_secs(1));
                }
                if media != before {
                    send(media.clone());
                }
            }
        });
    });
    tx
}
