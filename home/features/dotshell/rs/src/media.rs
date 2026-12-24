// The media player over MPRIS (Media.qml): whatever began to play last, also
// once it is paused, else the first player. Its own thread and session bus connection; reads again when a
// player comes, goes or changes. Players do not announce their position, so
// while the Music dropdown is open and something plays it is asked once a
// second, as MusicPanel.qml's timer did.
use crate::app::App;
use crate::dbus::{get, prop, Props};
use crate::tip::tell as say;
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
    /// What it lets one do.
    pub can: Can,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Can {
    pub toggle: bool,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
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
    /// So many seconds on, or back.
    Step(f64),
}

/// What the keys for it do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Toggle,
    Next,
    Previous,
    Forward,
    Back,
}

impl Key {
    pub fn of(s: &str) -> Option<Key> {
        Some(match s {
            "toggle" => Key::Toggle,
            "next" => Key::Next,
            "previous" => Key::Previous,
            "forward" => Key::Forward,
            "back" => Key::Back,
            _ => return None,
        })
    }
}

/// A step while the key is held.
const STEP: f64 = 5.0;
/// So long after a key something that changes is its doing.
const DOING: Duration = Duration::from_millis(1800);

pub fn key(app: &mut App, k: Key) {
    if app.st.media.has {
        if let Some(no) = cannot(k, &app.st.media) {
            return say(app, no);
        }
    }
    let _ = app.services.media.try_send(match k {
        Key::Toggle => Ask::Toggle,
        Key::Next => Ask::Next,
        Key::Previous => Ask::Previous,
        Key::Forward => Ask::Step(STEP),
        Key::Back => Ask::Step(-STEP),
    });
    if !app.st.media.has {
        return say(app, "Nothing is playing");
    }
    app.st.media_key = Some((k, Instant::now()));
}

/// Why a key can do nothing, if it can't.
fn cannot(k: Key, m: &Media) -> Option<&'static str> {
    match k {
        Key::Toggle if !m.can.toggle => Some(if m.playing { "This can’t be paused" } else { "This can’t be played from here" }),
        Key::Next if !m.can.next => Some("There is no next one"),
        Key::Previous if !m.can.previous => Some("There is no previous one"),
        Key::Forward | Key::Back if !m.can.seek => Some("This can’t be wound"),
        _ => None,
    }
}

/// Another picture of what plays.
pub fn told(app: &mut App, new: Media) {
    let key = app.st.media_key.filter(|k| k.1.elapsed() < DOING).map(|k| k.0);
    let says = key.and_then(|k| says(k, &app.st.media, &new));
    app.st.media = new;
    if let Some(s) = says {
        say(app, &s);
    }
}

/// What a key did, in words, if this is what it did.
fn says(k: Key, was: &Media, now: &Media) -> Option<String> {
    let clock = |s: f64| format!("{}:{:02}", s as i64 / 60, s as i64 % 60);
    let short = |s: &str| if s.chars().count() > 44 { s.chars().take(43).collect::<String>().trim_end().to_string() + "…" } else { s.to_string() };
    let name = || [&now.title, &now.artist].iter().filter(|s| !s.is_empty()).map(|s| short(s)).collect::<Vec<_>>().join("  ·  ");
    match k {
        Key::Toggle if was.playing != now.playing => Some(if now.playing { name() } else { "Paused".into() }),
        // (Another one goes on.)
        Key::Toggle if now.playing && was.title != now.title => Some("Paused".into()),
        Key::Next | Key::Previous if (&was.title, &was.artist) != (&now.title, &now.artist) => Some(name()),
        Key::Forward | Key::Back if was.position != now.position => Some(if now.length > 0.0 { format!("{} of {}", clock(now.position), clock(now.length)) } else { clock(now.position) }),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

/// Which of the players the keys and the dropdown mean: the one that began
/// to play last, also after it was paused.
#[derive(Default)]
struct Memory {
    last: String,
    playing: Vec<String>,
}

impl Memory {
    fn choose(&mut self, all: &[(&str, bool)]) -> Option<usize> {
        let playing: Vec<String> = all.iter().filter(|p| p.1).map(|p| p.0.to_string()).collect();
        if let Some(new) = playing.iter().find(|p| !self.playing.contains(p)) {
            self.last = new.clone();
        } else if !playing.is_empty() && !playing.contains(&self.last) {
            // (Paused while another goes on: that one is heard.)
            self.last = playing[0].clone();
        }
        self.playing = playing;
        all.iter().position(|p| p.0 == self.last).or((!all.is_empty()).then_some(0))
    }
}

const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";

/// The chosen player and what it allows.
#[derive(Default)]
struct Player {
    bus: String,
    track: Option<OwnedObjectPath>,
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

async fn read(c: &Connection, mem: &mut Memory) -> (Media, Player) {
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
    let all: Vec<(&str, bool)> = players.iter().map(|(n, p)| (n.as_str(), prop::<String>(p, "PlaybackStatus").as_deref() == Some("Playing"))).collect();
    let Some(i) = mem.choose(&all) else { return out };
    let (bus, p) = &players[i];
    let meta: Props = prop(p, "Metadata").unwrap_or_default();
    let playing = prop::<String>(p, "PlaybackStatus").as_deref() == Some("Playing");
    let artist = prop::<Vec<String>>(&meta, "xesam:artist").map(|a| a.join(", ")).or_else(|| prop::<String>(&meta, "xesam:artist")).unwrap_or_default();
    let can = |k: &str| prop::<bool>(p, k) == Some(true);
    out.0 = Media {
        has: true,
        playing,
        title: prop::<String>(&meta, "xesam:title").unwrap_or_default(),
        artist,
        album: prop::<String>(&meta, "xesam:album").unwrap_or_default(),
        app: get::<String>(c, bus, PATH, "org.mpris.MediaPlayer2", "Identity").await.unwrap_or_default(),
        length: micros(meta.get("mpris:length")).unwrap_or(0.0) / 1e6,
        position: micros(p.get("Position")).unwrap_or(0.0) / 1e6,
        can: Can { toggle: can(if playing { "CanPause" } else { "CanPlay" }), next: can("CanGoNext"), previous: can("CanGoPrevious"), seek: can("CanSeek") },
    };
    out.1 = Player {
        bus: bus.clone(),
        track: prop::<OwnedObjectPath>(&meta, "mpris:trackid")
            .or_else(|| prop::<String>(&meta, "mpris:trackid").and_then(|s| OwnedObjectPath::try_from(s).ok())),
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
            let Some(c) = crate::bus::session() else { return };
            let owners = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus").unwrap()
                .member("NameOwnerChanged").unwrap().arg0ns("org.mpris.MediaPlayer2").unwrap().build();
            // Property changes and Seeked, from any player.
            let player = MatchRule::builder().msg_type(zbus::message::Type::Signal).path(PATH).unwrap().build();
            let (Ok(mut a), Ok(mut b)) = (MessageStream::for_match_rule(owners, &c, Some(64)).await, MessageStream::for_match_rule(player, &c, Some(256)).await) else { return };
            let mut mem = Memory::default();
            let (mut media, mut pl) = read(&c, &mut mem).await;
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
                        (media, pl) = read(&c, &mut mem).await;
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
                                    (media, pl) = read(&c, &mut mem).await;
                                }
                            }
                            Ask::Toggle if media.can.toggle => call("PlayPause").await,
                            Ask::Next if media.can.next => call("Next").await,
                            Ask::Previous if media.can.previous => call("Previous").await,
                            Ask::Seek(f) if media.can.seek && media.length > 0.0 => {
                                let to = (f.clamp(0.0, 1.0) * media.length * 1e6) as i64;
                                let r = match &pl.track {
                                    Some(t) => c.call_method(Some(pl.bus.as_str()), PATH, Some(PLAYER), "SetPosition", &(ObjectPath::from(t), to)).await,
                                    None => c.call_method(Some(pl.bus.as_str()), PATH, Some(PLAYER), "Seek", &(to - (media.position * 1e6) as i64,)).await,
                                };
                                if r.is_ok() {
                                    media.position = to as f64 / 1e6;
                                }
                            }
                            Ask::Step(by) if media.can.seek => {
                                let at = get::<i64>(&c, &pl.bus, PATH, PLAYER, "Position").await.unwrap_or((media.position * 1e6) as i64) as f64 / 1e6;
                                // (Not over the end: that would be the next one.)
                                let last = if media.length > 0.0 { (media.length - 2.0).max(at) } else { f64::MAX };
                                let to = (at + by).clamp(0.0, last);
                                if c.call_method(Some(pl.bus.as_str()), PATH, Some(PLAYER), "Seek", &(((to - at) * 1e6) as i64,)).await.is_ok() {
                                    media.position = to;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_that_played_last_is_meant() {
        let mut m = Memory::default();
        assert_eq!(m.choose(&[]), None);
        assert_eq!(m.choose(&[("a", false), ("b", false)]), Some(0));
        assert_eq!(m.choose(&[("a", false), ("b", true)]), Some(1));
        // Paused, it still is; even if there are others.
        assert_eq!(m.choose(&[("a", false), ("b", false), ("c", false)]), Some(1));
        // Another begins beside it; that one pauses, and the first is heard.
        assert_eq!(m.choose(&[("a", false), ("b", true)]), Some(1));
        assert_eq!(m.choose(&[("a", true), ("b", true)]), Some(0));
        assert_eq!(m.choose(&[("a", false), ("b", true)]), Some(1));
        // It is closed.
        assert_eq!(m.choose(&[("a", false)]), Some(0));
    }

    #[test]
    fn a_key_says_what_it_did() {
        let a = Media { has: true, playing: true, title: "One".into(), artist: "Them".into(), length: 200.0, position: 60.0, ..Default::default() };
        let b = Media { title: "Two".into(), ..a.clone() };
        assert_eq!(says(Key::Next, &a, &b).as_deref(), Some("Two  ·  Them"));
        let lone = Media { can: Can { toggle: true, ..Default::default() }, ..a.clone() };
        assert_eq!((cannot(Key::Toggle, &lone), cannot(Key::Next, &lone), cannot(Key::Back, &lone)), (None, Some("There is no next one"), Some("This can’t be wound")));
        assert_eq!(says(Key::Next, &a, &Media { playing: false, ..a.clone() }), None, "between two songs");
        assert_eq!(says(Key::Toggle, &a, &Media { playing: false, ..a.clone() }).as_deref(), Some("Paused"));
        assert_eq!(says(Key::Forward, &a, &Media { position: 65.0, ..a.clone() }).as_deref(), Some("1:05 of 3:20"));
        assert_eq!(says(Key::Toggle, &a, &a), None);
        assert_eq!(says(Key::Toggle, &a, &b).as_deref(), Some("Paused"), "and the other goes on");
    }
}
