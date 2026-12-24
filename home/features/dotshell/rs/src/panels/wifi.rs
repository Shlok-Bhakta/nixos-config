// The Wi-Fi page's own: every network nearby (a new secured one asks for its
// password, and its name for you if it wants one, right under its row; what
// else can be done with one that is saved opens there too), and in the
// details the VPNs and the traffic.
use super::drawer::{self, Drawers, LINE};
use super::kit::{self, Row, FG, GOLD, LILAC, MUT, STEP};
use super::phase::{icon, label};
use super::settings::{order, Part};
use super::Panel;
use crate::art;
use crate::join::Secret;
use crate::net::{Ask, Online};
use crate::state::State;
use crate::theme::{GREEN, RED};
use crate::ui::text::Style;
use crate::ui::{fill, Ui};
use crate::view::{keys, Cx, Key, Out};
use std::time::{Duration, Instant};

/// What is open under a network.
enum Under {
    /// Its password is being typed; with a name before that, if it wants one.
    Login { who: Option<String>, pw: String, at_who: bool },
    More(More),
}

/// What there is to do with one that is saved.
#[derive(Default)]
struct More {
    /// Forget has been pressed once.
    sure: bool,
    /// The password: asked for, and as it came.
    asked: bool,
    pw: Option<Secret>,
    copied: bool,
}

impl Under {
    fn tall(&self) -> f32 {
        match self {
            Under::Login { who, .. } => if who.is_some() { 2.0 * STEP } else { STEP },
            Under::More(m) => LINE + if m.pw.is_some() { STEP } else { 0.0 },
        }
    }
}

#[derive(Default)]
pub struct Wifi {
    /// The network something is open under, and what is there (or still is,
    /// on its way shut).
    open: Option<String>,
    under: Vec<(String, Under)>,
    drawers: Drawers,
    /// The name typed last.
    who: String,
    /// The networks as shown, and whether someone is on them.
    order: Vec<String>,
    held: bool,
    /// One is being joined.
    joining: bool,
    /// When the last one that would not be joined said so.
    failed: Option<Instant>,
}

impl Wifi {
    fn begin(&mut self, ssid: &str, what: Under) {
        self.under.retain(|u| u.0 != ssid);
        self.under.push((ssid.into(), what));
        self.open = Some(ssid.into());
    }

    fn login(&mut self, ssid: &str, enterprise: bool) {
        let who = enterprise.then(|| self.who.clone());
        let at_who = who.as_ref().is_some_and(|w| w.is_empty());
        self.begin(ssid, Under::Login { who, pw: String::new(), at_who });
    }

    fn now(&mut self) -> Option<(&str, &mut Under)> {
        let open = self.open.as_ref()?;
        self.under.iter_mut().find(|u| u.0 == *open).map(|u| (u.0.as_str(), &mut u.1))
    }

    fn typed(&mut self) -> Option<&mut String> {
        match self.now()?.1 {
            Under::Login { who: Some(who), at_who: true, .. } => Some(who),
            Under::Login { pw, .. } => Some(pw),
            _ => None,
        }
    }
}

/// Both speeds in one unit, megabytes once either is past 100 KB/s.
fn rate(bytes: f64, mega: bool) -> String {
    if mega {
        format!("{:.*} MB/s", if bytes >= 1e7 { 0 } else { 1 }, bytes / 1e6)
    } else {
        format!("{:.0} KB/s", bytes / 1e3)
    }
}

/// A line to type in: an icon, what is typed (a password as dots), a caret.
#[allow(clippy::too_many_arguments)]
fn line(ui: &mut Ui, y: f32, id: &str, rows: &[&str], hint: &str, typed: &str, dots: bool, on: bool) {
    let tx = drawer::field(ui, y, rows, if on { GOLD.a(0.45) } else { FG.a(0.12) });
    let w = ui.w;
    let all;
    let s = if dots {
        all = "•".repeat(typed.chars().count().min(32));
        &all
    } else {
        typed
    };
    let (s, c) = if typed.is_empty() { (hint, MUT) } else { (s, FG) };
    let (tw, _) = ui.label(tx, y + 10.0, s, Style::new(14.0, c).phase(false), Some(w - 60.0));
    if on {
        let cx = if typed.is_empty() { tx - 3.0 } else { tx + tw + 2.0 };
        ui.paint(|pm, _| fill(pm, cx, y + 11.0, 1.5, kit::ROW - 22.0, GOLD));
    }
    let x = ui.x;
    ui.hit(x, y, w, kit::ROW, id);
}

fn more(ui: &mut Ui, m: &More, n: &crate::net::Network, online: Online) {
    let mut all: Vec<(&str, &str, bool)> = vec![];
    if n.active && online == Online::Portal {
        all.push(("Sign in", "signin", false));
    }
    all.push(if n.active { ("Disconnect", "off", false) } else { ("Connect", "join", false) });
    all.push((if m.sure { "Sure?" } else { "Forget" }, "forget", m.sure));
    if n.secure {
        all.push(("Password", "show", false));
    }
    drawer::buttons(ui, 1.0, &all);
    let Some(Secret(pw, _)) = &m.pw else { return };
    let y = LINE;
    let tx = drawer::field(ui, y, art::LOCK, FG.a(0.12));
    let (x, w) = (ui.x, ui.w);
    if pw.is_empty() {
        label(ui, tx, y + 10.0, w - 60.0, "No password saved here", 14.0, MUT, false);
        return;
    }
    label(ui, tx, y + 10.0, w - 120.0, pw, 14.0, FG, false);
    let mid = y + kit::ROW / 2.0;
    let c = if m.copied { GREEN } else { MUT };
    kit::press(ui, "copy", x + w - kit::INSET - 40.0, mid, if m.copied { art::CHECK } else { art::CLIP }, 2.2, c, false);
    kit::press(ui, "code", x + w - kit::INSET - 7.0, mid, art::QR, 2.2, MUT, false);
}

impl Part for Wifi {
    fn list(&mut self, ui: &mut Ui, st: &State) {
        let now = ui.now;
        self.joining = st.net.joining.is_some();
        // One that would not have us: its password again, and it says so in
        // red. (Only as it happens, and not over another being typed.)
        let refused = st.net.refused.as_ref();
        if let Some(r) = refused.filter(|r| self.failed != Some(r.at)) {
            self.failed = Some(r.at);
            let recent = now < r.at + Duration::from_millis(kit::FAIL_MS);
            if r.ask && recent && self.open.is_none() {
                let enterprise = st.net.networks.iter().any(|n| n.ssid == r.ssid && n.enterprise);
                self.login(&r.ssid, enterprise);
            }
        }
        // The password that was asked for.
        if let (Some((ssid, Under::More(m))), Some((of, pw))) = (self.now(), &st.net.shown) {
            if m.asked && ssid == of {
                m.pw = Some(pw.clone());
            }
        }
        let open = self.now().map(|(s, u)| (s.to_string(), u.tall()));
        self.drawers.keep(open.as_ref().map(|o| (o.0.as_str(), o.1)), now);
        self.under.retain(|u| self.drawers.has(&u.0));
        let held = self.held || self.open.is_some();
        for i in order(&mut self.order, st.net.networks.iter().map(|n| n.ssid.as_str()), held) {
            let n = &st.net.networks[i];
            // Being joined: a light goes round where its mark was.
            let joining = st.net.joining.as_ref() == Some(&n.ssid);
            let k = ui.ease(&format!("join:{}", n.ssid), if joining { 1.0 } else { 0.0 }, kit::HOVER_MS).clamp(0.0, 1.0);
            let mark = if n.active { GOLD } else if n.known { FG } else { LILAC };
            let signal = format!("{}%", n.signal);
            let no = refused.filter(|r| r.ssid == n.ssid);
            let (value, tone) = match (st.net.online, no) {
                _ if joining => ("Connecting…", None),
                (_, Some(r)) => (if r.ask { "Wrong password" } else { "Didn't connect" }, Some(RED)),
                (Online::Portal, _) if n.active => ("Sign in", Some(GOLD)),
                (Online::No, _) if n.active => ("No internet", Some(RED)),
                _ => (signal.as_str(), None),
            };
            let row = Row { id: &format!("net:{}", n.ssid), mark: Some((mark.a(1.0 - k), n.active && k == 0.0)), name: &n.ssid, sub: if n.secure || joining || tone.is_some() { "" } else { "Open" }, value, tone, on: n.active, tail: 26.0, ..Default::default() };
            let (x, y, w, h) = kit::row(ui, &row);
            if k > 0.0 {
                kit::ring(ui, x + kit::INSET + 4.0, y + kit::ROW / 2.0, GOLD, k);
            }
            if let Some(r) = no.filter(|r| now < r.at + Duration::from_millis(kit::FAIL_MS)) {
                kit::failed(ui, x, y, w, h, r.at);
            }
            if n.known || n.active {
                kit::press(ui, &format!("more:{}", n.ssid), x + w - kit::INSET - 5.0, y + h / 2.0, art::MORE, 2.4, MUT.a(0.7), false);
            }
            if let Some((_, what)) = self.under.iter().find(|u| u.0 == n.ssid) {
                let live = self.open.as_ref() == Some(&n.ssid);
                self.drawers.draw(ui, &n.ssid, &mut |ui| match what {
                    Under::Login { who, pw, at_who } => {
                        let mut y = 0.0;
                        if let Some(who) = who {
                            line(ui, y, "who", art::PERSON, "Username", who, false, live && *at_who);
                            y += STEP;
                        }
                        line(ui, y, "pw", art::LOCK, "Password", pw, true, live && !*at_who);
                    }
                    Under::More(m) => more(ui, m, n, st.net.online),
                });
            }
        }
    }

    /// (Only where it shows.)
    fn typing(&self, st: &State) -> bool {
        let n = &st.net;
        let login = |s: &String| self.under.iter().any(|u| u.0 == *s && matches!(u.1, Under::Login { .. }));
        n.wifi_on && self.open.as_ref().is_some_and(|a| login(a) && n.networks.iter().any(|n| n.ssid == *a))
    }

    fn hold(&mut self, on: bool) {
        self.held = on;
    }

    fn away(&mut self) {
        self.open = None;
        self.under.clear();
        self.drawers.clear();
    }

    fn sight(&self, _: &State) -> Option<(f32, f32)> {
        let ssid = self.open.as_ref()?;
        let i = self.order.iter().position(|n| n == ssid)?;
        let tall = self.under.iter().find(|u| u.0 == *ssid)?.1.tall();
        Some((STEP * i as f32, kit::ROW + tall))
    }
}

impl Panel for Wifi {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let n = &st.net;
        for (i, v) in n.vpns.iter().enumerate() {
            kit::row(ui, &Row { id: &format!("vpn{i}"), name: &v.name, sub: if v.coming { "Connecting…" } else { &v.kind }, on: v.active, ..Default::default() });
        }
        if !n.vpns.is_empty() {
            kit::rule(ui);
        }
        let mega = n.down.max(n.up) >= 1e5;
        let (x, y) = (ui.x + kit::INSET, ui.next(6.0));
        for (dx, rows, v, c) in [(0.0, art::DOWN, n.down, LILAC), (kit::INNER / 2.0, art::UP, n.up, GOLD)] {
            icon(ui, x + dx + 7.0, y + 11.0, rows, 3.0, c, 1.0);
            label(ui, x + dx + 24.0, y, 140.0, &rate(v, mega), 17.0, FG, true);
        }
        ui.advance(24.0);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let on = self.open.clone();
        // What is under the open one.
        match self.now() {
            Some((_, Under::Login { at_who, .. })) if matches!(id, "who" | "pw") => {
                *at_who = id == "who";
                return cx.out.push(Out::Changed);
            }
            Some((ssid, Under::More(m))) => {
                let ssid = ssid.to_string();
                match id {
                    "show" => {
                        m.asked = !m.asked;
                        (m.pw, m.copied, m.sure) = (None, false, false);
                        cx.out.push(Out::Net(Ask::Show(m.asked.then_some(ssid))));
                        return cx.out.push(Out::Changed);
                    }
                    "copy" => {
                        m.copied = true;
                        return cx.out.extend(m.pw.clone().map(Out::Hush));
                    }
                    "code" => return cx.out.extend(m.pw.clone().map(|pw| Out::Wifi(ssid, pw))),
                    "forget" if !m.sure => {
                        m.sure = true;
                        return cx.out.push(Out::Changed);
                    }
                    "signin" => {
                        cx.out.extend([Out::Net(Ask::SignIn), Out::Web(crate::net::SIGN_IN.into()), Out::ClosePanel]);
                    }
                    "forget" => cx.out.push(Out::Net(Ask::Forget(ssid))),
                    "off" => cx.out.push(Out::Net(Ask::Disconnect(ssid))),
                    "join" => cx.out.push(Out::Net(Ask::Connect(ssid, None))),
                    _ => {}
                }
            }
            _ => {}
        }
        self.open = None;
        let n = &cx.st.net;
        let nth = |s: &str| id.strip_prefix(s).and_then(|i| i.parse::<usize>().ok());
        let net = |s: &str| id.strip_prefix(s).and_then(|s| n.networks.iter().find(|n| n.ssid == s));
        if id == "wifi" {
            cx.out.push(Out::Net(Ask::ToggleWifi));
        } else if let Some(net) = net("more:").or(net("net:").filter(|n| n.active)) {
            // (A second time shuts it.)
            if on.as_ref() != Some(&net.ssid) {
                self.begin(&net.ssid, Under::More(More::default()));
            }
        } else if let Some(net) = net("net:") {
            if n.joining.as_ref() == Some(&net.ssid) {
                return;
            }
            if net.known || !net.secure {
                cx.out.push(Out::Net(Ask::Connect(net.ssid.clone(), None)));
            } else {
                self.login(&net.ssid, net.enterprise);
            }
        } else if let Some(v) = nth("vpn").and_then(|i| n.vpns.get(i)) {
            cx.out.push(Out::Net(Ask::ToggleVpn(v.name.clone())));
        }
        cx.out.push(Out::Changed);
    }

    fn animating(&self, now: Instant) -> bool {
        self.joining || self.drawers.busy(now) || self.failed.is_some_and(|at| now < at + Duration::from_millis(kit::FAIL_MS))
    }

    fn paste(&mut self, text: &str, cx: &mut Cx) {
        let typing = self.typing(cx.st);
        if let Some(typed) = self.typed().filter(|_| typing) {
            typed.extend(text.chars().filter(|c| !c.is_control()));
        }
    }

    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        let Some((ssid, Under::Login { who, pw, at_who })) = self.now() else {
            // (What is open shuts first.)
            let shut = k.code == keys::ESC && self.open.take().is_some();
            if shut {
                cx.out.push(Out::Changed);
            }
            return shut;
        };
        match k.code {
            keys::ESC => self.open = None,
            keys::ENTER | keys::KPENTER if *at_who => *at_who = false,
            keys::ENTER | keys::KPENTER => {
                if !pw.is_empty() && who.as_ref().map_or(true, |w| !w.is_empty()) {
                    let (ssid, secret) = (ssid.to_string(), Secret(pw.clone(), who.clone()));
                    self.who = secret.1.clone().unwrap_or_default();
                    cx.out.push(Out::Net(Ask::Connect(ssid, Some(secret))));
                    self.open = None;
                }
            }
            keys::TAB | keys::UP | keys::DOWN if who.is_some() => *at_who = !*at_who,
            keys::BACKSPACE => {
                let typed = match who {
                    Some(who) if *at_who => who,
                    _ => pw,
                };
                if k.ctrl {
                    typed.clear();
                } else {
                    typed.pop();
                }
            }
            _ => match k.ch {
                Some(c) if !c.is_control() && !k.ctrl && !k.logo => self.typed().into_iter().for_each(|t| t.push(c)),
                // Whatever else a key does here, not while typing.
                _ => return !k.ctrl && !k.logo || matches!(k.code, keys::UP | keys::DOWN | keys::LEFT | keys::RIGHT | keys::TAB),
            },
        }
        cx.out.push(Out::Changed);
        true
    }
}
