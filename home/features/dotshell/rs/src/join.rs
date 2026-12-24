// Joining a Wi-Fi network, from the click to what comes of it: a new network
// is saved and started in one go, and if it does not come up what was saved
// for it goes again, so that a mistyped password can be typed anew. What was
// saved before is never deleted, and gets another password only once one has
// been typed. What NetworkManager does is behind `Manager` (net.rs).
use std::time::{Duration, Instant};
use zbus::zvariant::OwnedObjectPath as Path;

/// What was typed, and for whom where a network wants a name too: it is
/// never printed.
#[derive(Clone, PartialEq)]
pub struct Secret(pub String, pub Option<String>);

impl From<String> for Secret {
    fn from(password: String) -> Secret {
        Secret(password, None)
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("(typed)")
    }
}

/// NetworkManager, for the one network asked for.
pub trait Manager {
    /// Saves a profile and starts it: the profile, and what runs.
    async fn add(&mut self, password: Option<&Secret>) -> Option<(Path, Path)>;
    async fn start(&mut self, profile: &Path) -> Option<Path>;
    async fn set_password(&mut self, profile: &Path, password: &Secret) -> bool;
    async fn delete(&mut self, profile: &Path);
    /// NM_ACTIVE_CONNECTION_STATE_* of what runs, if it still does.
    async fn state(&mut self, running: &Path) -> Option<u32>;
}

/// A StateChanged signal: of a device, or of what runs on it.
#[derive(Clone, Debug)]
pub enum Heard {
    Device { path: String, state: u32, reason: u32 },
    Running { path: String, reason: u32 },
}

/// It did not come up.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub ssid: String,
    pub at: Instant,
    /// For want of the right password, as far as one can tell.
    pub ask: bool,
}

/// NetworkManager gives up long before; should it not, we do.
const PATIENCE: Duration = Duration::from_secs(90);

struct Attempt {
    ssid: String,
    secure: bool,
    device: Path,
    /// The profile this attempt saved.
    made: Option<Path>,
    running: Path,
    until: Instant,
    /// NetworkManager missed a password.
    wrong: bool,
}

#[derive(Default)]
pub struct Joins {
    now: Option<Attempt>,
    refused: Option<Refused>,
}

impl Joins {
    /// Join `ssid` on `device`: by its profile, if one is saved.
    #[allow(clippy::too_many_arguments)]
    pub async fn join(&mut self, m: &mut impl Manager, ssid: &str, secure: bool, device: &Path, saved: Option<&Path>, password: Option<&Secret>, now: Instant) {
        self.refused = None;
        // Another one while the last is still trying: that never came up.
        if let Some(made) = self.now.take().and_then(|a| a.made) {
            m.delete(&made).await;
        }
        let started = match (saved, password) {
            (None, _) => m.add(password).await.map(|(made, running)| (Some(made), running)),
            (Some(p), None) => m.start(p).await.map(|r| (None, r)),
            (Some(p), Some(typed)) => match m.set_password(p, typed).await {
                true => m.start(p).await.map(|r| (None, r)),
                false => None,
            },
        };
        match started {
            Some((made, running)) => self.now = Some(Attempt { ssid: ssid.into(), secure, device: device.clone(), made, running, until: now + PATIENCE, wrong: false }),
            None => self.refused = Some(Refused { ssid: ssid.into(), at: now, ask: secure && password.is_some() }),
        }
    }

    pub fn heard(&mut self, h: &Heard) {
        let Some(a) = self.now.as_mut() else { return };
        a.wrong |= match h {
            // Failed for want of secrets.
            Heard::Device { path, state: 120, reason: 7 } => path == a.device.as_str(),
            // No secrets, or the login failed.
            Heard::Running { path, reason: 9 | 10 } => path == a.running.as_str(),
            _ => false,
        };
    }

    /// How is it getting on? True once it is over, one way or the other.
    pub async fn look(&mut self, m: &mut impl Manager, now: Instant) -> bool {
        let Some(a) = &self.now else { return false };
        match m.state(&a.running).await {
            // Unknown, activating.
            Some(0 | 1) if now < a.until => return false,
            Some(2) => self.now = None,
            _ => {
                let Some(a) = self.now.take() else { return false };
                if let Some(made) = &a.made {
                    m.delete(made).await;
                }
                self.refused = Some(Refused { ask: a.secure && (a.made.is_some() || a.wrong), ssid: a.ssid, at: now });
            }
        }
        true
    }

    pub fn joining(&self) -> Option<&str> {
        self.now.as_ref().map(|a| a.ssid.as_str())
    }

    pub fn refused(&self) -> Option<&Refused> {
        self.refused.as_ref()
    }

    /// Saved by an attempt that may yet fail: not a known network.
    pub fn trying(&self, profile: &Path) -> bool {
        self.now.as_ref().is_some_and(|a| a.made.as_ref() == Some(profile))
    }

    pub fn until(&self) -> Option<Instant> {
        self.now.as_ref().map(|a| a.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_lite::future::block_on;

    fn path(s: &str) -> Path {
        Path::try_from(s).unwrap()
    }

    /// One network that takes one password.
    #[derive(Default)]
    struct Fake {
        right: &'static str,
        saved: Vec<(Path, String)>,
        /// What runs, with its state: 1 until `settle`.
        runs: Vec<(Path, Path, u32)>,
        n: u32,
        log: Vec<&'static str>,
    }

    impl Fake {
        fn run(&mut self, profile: &Path) -> Path {
            self.n += 1;
            let r = path(&format!("/active/{}", self.n));
            self.runs.push((r.clone(), profile.clone(), 1));
            r
        }
        /// NetworkManager has made up its mind: what it says, if it failed.
        fn settle(&mut self) -> Option<Heard> {
            let (_, p, s) = self.runs.last_mut().unwrap();
            if self.saved.iter().any(|x| x.0 == *p && x.1 == self.right) {
                *s = 2;
                return None;
            }
            self.runs.pop();
            Some(Heard::Device { path: "/device/1".into(), state: 120, reason: 7 })
        }
    }

    impl Manager for Fake {
        async fn add(&mut self, password: Option<&Secret>) -> Option<(Path, Path)> {
            let pw = password.map_or("", |p| p.0.as_str());
            // (As NetworkManager: no password is that short.)
            if password.is_some() && pw.len() < 8 {
                return None;
            }
            self.log.push("add");
            let p = path(&format!("/profile/new{}", self.n));
            self.saved.push((p.clone(), pw.into()));
            Some((p.clone(), self.run(&p)))
        }
        async fn start(&mut self, profile: &Path) -> Option<Path> {
            self.log.push("start");
            Some(self.run(profile))
        }
        async fn set_password(&mut self, profile: &Path, password: &Secret) -> bool {
            self.log.push("set");
            self.saved.iter_mut().filter(|s| s.0 == *profile).for_each(|s| s.1 = password.0.clone());
            true
        }
        async fn delete(&mut self, profile: &Path) {
            self.log.push("delete");
            self.saved.retain(|s| s.0 != *profile);
        }
        async fn state(&mut self, running: &Path) -> Option<u32> {
            self.runs.iter().find(|r| r.0 == *running).map(|r| r.2)
        }
    }

    fn join(j: &mut Joins, m: &mut Fake, saved: Option<&Path>, pw: Option<&str>, now: Instant) {
        block_on(j.join(m, "cafe", true, &path("/device/1"), saved, pw.map(|p| Secret::from(p.to_string())).as_ref(), now));
    }

    #[test]
    fn a_mistyped_password_leaves_nothing_and_is_asked_for_again() {
        let (mut j, mut m, t) = (Joins::default(), Fake { right: "correct horse", ..Default::default() }, Instant::now());
        join(&mut j, &mut m, None, Some("correct hose"), t);
        assert!(j.joining() == Some("cafe") && j.trying(&m.saved[0].0));
        assert!(!block_on(j.look(&mut m, t)));
        let h = m.settle().unwrap();
        j.heard(&h);
        assert!(block_on(j.look(&mut m, t)));
        assert_eq!((j.joining(), j.refused().map(|r| r.ask), m.saved.len()), (None, Some(true), 0));
        // Too short to even try.
        join(&mut j, &mut m, None, Some("short"), t);
        assert_eq!((j.joining(), j.refused().map(|r| r.ask)), (None, Some(true)));
        // Typed right it is there to stay.
        join(&mut j, &mut m, None, Some("correct horse"), t);
        assert!(j.refused().is_none() && m.settle().is_none());
        assert!(block_on(j.look(&mut m, t)));
        assert!(j.joining().is_none() && j.refused().is_none() && m.saved.len() == 1);
    }

    #[test]
    fn what_was_saved_before_stays_and_changes_only_once_typed() {
        let old = path("/profile/old");
        let (mut j, mut m, t) = (Joins::default(), Fake { right: "the new one", saved: vec![(old.clone(), "the old one".into())], ..Default::default() }, Instant::now());
        join(&mut j, &mut m, Some(&old), None, t);
        assert!(!j.trying(&old));
        let h = m.settle().unwrap();
        j.heard(&h);
        assert!(block_on(j.look(&mut m, t)));
        assert!(j.refused().unwrap().ask);
        assert_eq!((m.log.as_slice(), m.saved[0].1.as_str()), (&["start"][..], "the old one"));
        join(&mut j, &mut m, Some(&old), Some("the new one"), t);
        assert!(m.settle().is_none() && block_on(j.look(&mut m, t)) && j.refused().is_none());
        assert_eq!((m.log.as_slice(), m.saved.len(), m.saved[0].1.as_str()), (&["start", "set", "start"][..], 1, "the new one"));
    }

    #[test]
    fn out_of_reach_is_no_wrong_password() {
        let old = path("/profile/old");
        let (mut j, mut m, t) = (Joins::default(), Fake { right: "x", saved: vec![(old.clone(), "y".into())], ..Default::default() }, Instant::now());
        join(&mut j, &mut m, Some(&old), None, t);
        m.settle();
        // Another device's trouble, and this one's for another reason.
        j.heard(&Heard::Device { path: "/device/2".into(), state: 120, reason: 7 });
        j.heard(&Heard::Device { path: "/device/1".into(), state: 120, reason: 53 });
        assert!(block_on(j.look(&mut m, t)));
        assert!(!j.refused().unwrap().ask && m.saved.len() == 1);
    }

    #[test]
    fn one_given_up_or_given_up_on_takes_its_profile_along() {
        let (mut j, mut m, t) = (Joins::default(), Fake { right: "x", ..Default::default() }, Instant::now());
        join(&mut j, &mut m, None, Some("first try"), t);
        join(&mut j, &mut m, None, Some("second try"), t);
        assert_eq!(m.log, ["add", "delete", "add"]);
        assert!(!block_on(j.look(&mut m, t + Duration::from_secs(60))));
        assert!(block_on(j.look(&mut m, t + PATIENCE)));
        assert!(m.saved.is_empty() && j.refused().is_some());
    }

    #[test]
    fn a_password_is_never_printed() {
        let ask = crate::net::Ask::Connect("cafe".into(), Some(Secret("correct horse".into(), Some("me".into()))));
        assert_eq!(format!("{ask:?}"), "Connect(\"cafe\", Some((typed)))");
    }
}
