// Github.qml's facts: the last year of GitHub contributions, one string of
// levels (0-4) per week, oldest first, Sunday first. The launcher's left
// pane shows the streak and half a year of it. Fetching is ported with
// Github.qml; until then only the demo fills it.

#[derive(Clone, Debug, Default)]
pub struct Github {
    /// Contributions in the year (not shown by the launcher).
    #[allow(dead_code)]
    pub total: u32,
    pub weeks: Vec<String>,
}

impl Github {
    pub fn known(&self) -> bool {
        !self.weeks.is_empty()
    }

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

    /// The same sample year as Github.qml under DOTSHELL_DEMO=1.
    pub fn demo() -> Github {
        let h = crate::launcher::apps::hash;
        let mut weeks = vec![];
        for w in 0..53 {
            let mut week = String::new();
            for d in 0..(if w == 52 { 2 } else { 7 }) {
                // The last twelve days all count, so the streak shows.
                let r = if w * 7 + d >= 354 { 50 + h(&format!("gh{w}.{d}")) % 50 } else { h(&format!("gh{w}.{d}")) % 100 };
                week.push(match r {
                    0..=37 => '0',
                    38..=61 => '1',
                    62..=79 => '2',
                    80..=92 => '3',
                    _ => '4',
                });
            }
            weeks.push(week);
        }
        Github { total: 2054, weeks }
    }
}
