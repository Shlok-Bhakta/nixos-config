// Github.qml: the last year of GitHub contributions, asked for through the
// `gh` command with whatever account it is logged in to (there is no API
// without its token). Without `gh`, or logged out, there is simply nothing
// to show. The launcher shows it; it calls refresh() when it appears.
use crate::state::State;
use crate::when;
use std::sync::OnceLock;

#[derive(Default)]
pub struct Github {
    /// Contributions in the year.
    pub total: u32,
    /// One string of levels (0-4) per week, oldest first, Sunday first.
    pub weeks: Vec<String>,
    /// Seconds since the epoch.
    pub fetched_at: i64,
    fetching: bool,
    demo: bool,
}

impl Github {
    pub fn known(&self) -> bool {
        !self.weeks.is_empty()
    }

    #[allow(dead_code)] // the launcher's
    /// Days in a row with a contribution, up to today. A blank today does
    /// not break it: the day is not over.
    pub fn streak(&self) -> u32 {
        let days: Vec<u8> = self.weeks.concat().into_bytes();
        let mut end = days.len() as i64 - 1;
        if end >= 0 && days[end as usize] == b'0' {
            end -= 1;
        }
        let mut n = 0;
        while end >= 0 && days[end as usize] != b'0' {
            n += 1;
            end -= 1;
        }
        n
    }

    /// "<total> <week>,<week>,...", as `gh` answers and the cache keeps it.
    fn read(&mut self, line: &str) -> bool {
        let line = line.trim();
        let Some((total, weeks)) = line.split_once(' ') else { return false };
        if total.is_empty() || !total.bytes().all(|b| b.is_ascii_digit()) || weeks.is_empty() || !weeks.bytes().all(|b| (b'0'..=b'4').contains(&b) || b == b',') {
            return false;
        }
        self.total = total.parse().unwrap_or(0);
        self.weeks = weeks.trim().split(',').map(String::from).collect();
        true
    }
}

type Send = Box<dyn Fn(Option<String>) + std::marker::Send + Sync>;
static SEND: OnceLock<Send> = OnceLock::new();

/// Shows the last answer at once; `send` takes what `gh` says later.
pub fn start(st: &mut State, send: impl Fn(Option<String>) + std::marker::Send + Sync + 'static) {
    let _ = SEND.set(Box::new(send));
    if !st.github.known() {
        if let Some(text) = when::state_path("github.txt").and_then(|p| std::fs::read_to_string(p).ok()) {
            st.github.read(&text);
        }
    }
}

/// Called whenever something that shows the graph appears.
#[allow(dead_code)] // the launcher's
pub fn refresh(st: &mut State) {
    let now = when::now(st);
    let g = &mut st.github;
    if g.demo || g.fetching || now - g.fetched_at < 30 * 60 {
        return;
    }
    let Some(send) = SEND.get() else { return };
    g.fetching = true;
    std::thread::spawn(move || {
        let out = std::process::Command::new("gh")
            .args([
                "api",
                "graphql",
                "-f",
                "query={viewer{contributionsCollection{contributionCalendar{totalContributions weeks{contributionDays{contributionLevel}}}}}}",
                "--jq",
                r#".data.viewer.contributionsCollection.contributionCalendar | "\(.totalContributions) " + ([.weeks[] | [.contributionDays[].contributionLevel | {NONE:"0",FIRST_QUARTILE:"1",SECOND_QUARTILE:"2",THIRD_QUARTILE:"3",FOURTH_QUARTILE:"4"}[.]] | join("")] | join(","))"#,
            ])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
        send(out.ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()));
    });
}

pub fn apply(st: &mut State, text: Option<String>) {
    let now = when::now(st);
    let g = &mut st.github;
    g.fetching = false;
    // A failure waits out the half hour like a success does.
    g.fetched_at = now;
    let text = text.unwrap_or_default();
    if g.read(&text) {
        if let Some(p) = when::state_path("github.txt") {
            let _ = std::fs::write(p, text.trim());
        }
    }
}

pub fn demo(st: &mut State) {
    let mut out = vec![];
    for w in 0..53 {
        let mut week = String::new();
        for d in 0..(if w == 52 { 2 } else { 7 }) {
            // The last twelve days all count, so the streak shows.
            let h = when::hash(&format!("gh{w}.{d}"));
            let r = if w * 7 + d >= 354 { 50 + h % 50 } else { h % 100 };
            week.push(if r < 38 { '0' } else if r < 62 { '1' } else if r < 80 { '2' } else if r < 93 { '3' } else { '4' });
        }
        out.push(week);
    }
    st.github.weeks = out;
    st.github.total = 2054;
    st.github.demo = true;
}
