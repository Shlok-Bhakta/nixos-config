// The notification server: org.freedesktop.Notifications on the session
// bus, on its own thread and connection. It hands each notification to the
// main thread as it is (notifs.rs decides what to do with it) and signals
// what the main thread asks: a close, an action.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;

const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

/// The hint our own messages have.
pub const CHAT: &str = "x-dotshell-chat";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notif {
    pub id: u32,
    pub app: String,
    pub summary: String,
    /// Plain text (markup stripped).
    pub body: String,
    /// (key, label), in the sender's order.
    pub actions: Vec<(String, String)>,
    pub critical: bool,
    /// Stays after an action is invoked.
    pub resident: bool,
    /// Toast only, never kept in the panel.
    pub transient: bool,
    /// An answer to what was just asked for: shown also while others are held.
    pub asked: bool,
    /// ms as sent: -1 = ours, 0 = never.
    pub timeout: i32,
    /// x-canonical-private-synchronous: a newer one with the tag replaces it.
    pub tag: Option<String>,
    /// An app's on the iPhone, not this machine's.
    pub phone: bool,
    /// The conversation it is about, if it is ours (imsg.rs).
    pub chat: Option<String>,
    /// A message, and from someone we know of (main.rs).
    pub from: Option<crate::imsg::Sender>,
}

/// What the phone link itself is called where it has something to say.
pub const IPHONE: &str = "iPhone";

impl Notif {
    /// One of the phone's own apps has it to say, not the link to the phone (a
    /// file that came, a network to trust).
    pub fn from_phone(&self) -> bool {
        self.phone && self.app != IPHONE
    }

    /// "default" is what a click on the card means, not a button.
    pub fn buttons(&self) -> impl Iterator<Item = &(String, String)> {
        self.actions.iter().filter(|a| a.0 != "default")
    }
}

#[derive(Clone, Debug)]
pub enum Fact {
    /// New, or an update in place when the id is already held.
    Notify(Notif),
    /// The sender's CloseNotification.
    Close(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// NotificationClosed(id, reason).
    Closed(u32, u32),
    /// ActionInvoked(id, key).
    Action(u32, String),
    /// A message to answer in Messages: what its notification said.
    Chat(Notif),
    /// The code in one of them; to be typed where one was.
    Copy(String),
    Fill(String),
}

struct Server {
    send: Box<dyn Fn(Fact) + Send + Sync>,
    next: AtomicU32,
}

fn hint<T: TryFrom<OwnedValue>>(h: &HashMap<String, OwnedValue>, k: &str) -> Option<T> {
    h.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 { replaces_id } else { self.next.fetch_add(1, Ordering::Relaxed) };
        // Urgency is a byte by the spec; some senders use other integers.
        let urgency = hint::<u8>(&hints, "urgency")
            .map(|u| u as i64)
            .or_else(|| hint::<i32>(&hints, "urgency").map(|u| u as i64))
            .or_else(|| hint::<u32>(&hints, "urgency").map(|u| u as i64))
            .unwrap_or(1);
        // Tether brings the iPhone's: they are called what the app there is.
        let phone = hint::<String>(&hints, "x-kde-origin-name").is_some_and(|o| o == "iPhone");
        let app = hint::<String>(&hints, "x-kde-display-appname").filter(|a| phone && !a.is_empty()).unwrap_or(app_name);
        let app = if app == "Tether" { IPHONE.into() } else { app };
        let body = crate::notifs::plain(&body);
        let mut actions: Vec<(String, String)> = actions.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].clone(), c[1].clone())).collect();
        // A code that came by mail, say, is as good as one in a message.
        if phone && crate::imsg::code(&body).is_some() {
            actions.extend(crate::imsg::CODE.map(|(k, l)| (k.into(), l.into())));
        }
        let n = Notif {
            id,
            app,
            summary,
            body,
            actions,
            critical: urgency == 2,
            resident: hint::<bool>(&hints, "resident").unwrap_or(false),
            transient: hint::<bool>(&hints, "transient").unwrap_or(false),
            asked: false,
            timeout: expire_timeout,
            tag: hint::<String>(&hints, "x-canonical-private-synchronous").filter(|t| !t.is_empty()),
            phone,
            chat: hint::<String>(&hints, CHAT),
            from: None,
        };
        (self.send)(Fact::Notify(n));
        id
    }

    fn close_notification(&self, id: u32) {
        (self.send)(Fact::Close(id));
    }

    fn get_capabilities(&self) -> Vec<String> {
        vec!["actions".into(), "body".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("dotshell".into(), "dotshell".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }

    #[zbus(signal)]
    async fn notification_closed(e: &SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(e: &SignalEmitter<'_>, id: u32, action_key: &str) -> zbus::Result<()>;
}

/// Starts the server thread. Notifications go to `send`; closes and actions
/// to signal come back on the returned channel.
pub fn start(next: u32, send: impl Fn(Fact) + Send + Sync + 'static) -> async_channel::Sender<Ask> {
    let (tx, rx) = async_channel::unbounded::<Ask>();
    std::thread::spawn(move || {
        futures_lite::future::block_on(async {
            let server = Server { send: Box::new(send), next: AtomicU32::new(next) };
            let Some(conn) = crate::bus::session() else { return };
            let served = async {
                conn.object_server().at(PATH, server).await?;
                conn.request_name(IFACE).await
            };
            if let Err(e) = served.await {
                eprintln!("dotshell: no notification server: {e}");
                return;
            }
            let Ok(e) = SignalEmitter::new(&conn, PATH) else { return };
            while let Ok(ask) = rx.recv().await {
                let r = match ask {
                    Ask::Closed(id, reason) => Server::notification_closed(&e, id, reason).await,
                    Ask::Action(id, key) => Server::action_invoked(&e, id, &key).await,
                    // (Ours.)
                    Ask::Chat(..) | Ask::Copy(..) | Ask::Fill(..) => Ok(()),
                };
                if let Err(e) = r {
                    eprintln!("dotshell: notification signal: {e}");
                }
            }
        });
    });
    tx
}
