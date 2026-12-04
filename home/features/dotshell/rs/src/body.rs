// Body.qml: food and steps, read from the machine that keeps them: the
// `food` and `health` commands there, reached over ssh (no API to speak to).
// DOTSHELL_BODY_HOST names that machine ("local" when this is it); nothing
// shows until it has answered. Asked every ten minutes unless fresh, and
// again when the Body dropdown opens.
use crate::app::App;
use crate::state::State;
use crate::theme::*;
use crate::when;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

pub const STEP_GOAL: f64 = 10000.0;
pub const SPAN: usize = 28;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Day {
    pub kcal: f64,
    pub protein: f64,
    pub logged: bool,
    pub steps: f64,
}

#[derive(Default)]
pub struct Body {
    pub known: bool,
    pub plan: String,
    /// Today: what has been eaten, what the day allows, and kcal by meal.
    pub eaten: HashMap<String, f64>,
    pub target: HashMap<String, f64>,
    pub meals: HashMap<String, f64>,
    /// Steps in each hour of today.
    pub hours: [f64; 24],
    /// The last SPAN days, oldest first.
    pub days: Vec<Day>,
    /// Seconds since the epoch.
    fetched_at: i64,
    fetching: bool,
    demo: bool,
}

impl Body {
    /// (have, want) of one nutrient.
    pub fn of(&self, key: &str) -> (f64, f64) {
        (self.eaten.get(key).copied().unwrap_or(0.0), self.target.get(key).copied().unwrap_or(0.0))
    }
    pub fn steps(&self) -> f64 {
        self.hours.iter().sum()
    }
    pub fn meal(&self, m: &str) -> f64 {
        self.meals.get(m).copied().unwrap_or(0.0)
    }
}

fn host() -> String {
    std::env::var("DOTSHELL_BODY_HOST").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "crabcake".into())
}

fn script() -> String {
    format!(
        "food today --json | tr -d '\\n'; echo; food report --days {SPAN} --json | tr -d '\\n'; echo; \
         health query \"select date(datetime(start_at, substr(coalesce(tz,'+0000'),1,3)||' hours')) d, \
         cast(strftime('%H', datetime(start_at, substr(coalesce(tz,'+0000'),1,3)||' hours')) as integer) h, source s, sum(value) v \
         from samples where type = 'HKQuantityTypeIdentifierStepCount' and start_at > datetime('now','-{} days') group by d,h,s\" | tr -d '\\n'; echo",
        SPAN + 1
    )
}

type Send = Box<dyn Fn(String) + std::marker::Send + Sync>;
static SEND: OnceLock<Send> = OnceLock::new();

pub fn start(send: impl Fn(String) + std::marker::Send + Sync + 'static) {
    let _ = SEND.set(Box::new(send));
}

/// Asks again unless the last answer is younger than `fresh` seconds.
pub fn refresh(st: &mut State, fresh: i64) {
    let now = when::now(st);
    let b = &mut st.body;
    if b.demo || b.fetching || now - b.fetched_at < fresh {
        return;
    }
    let Some(send) = SEND.get() else { return };
    b.fetched_at = now;
    b.fetching = true;
    std::thread::spawn(move || {
        let (host, script) = (host(), script());
        let mut cmd = if host == "local" {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", &script]);
            c
        } else {
            let mut c = std::process::Command::new("ssh");
            c.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=6", &host, &script]);
            c
        };
        let out = cmd.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        send(out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default());
    });
}

/// The ten-minute timer, firing at once (triggeredOnStart).
pub fn arm(app: &mut App) {
    refresh(&mut app.st, 300);
    let every = Duration::from_secs(600);
    use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
    let _ = app.lp.insert_source(Timer::from_duration(every), move |_, _, app: &mut App| {
        refresh(&mut app.st, 300);
        TimeoutAction::ToDuration(every)
    });
}

fn num(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0)
}

fn numbers(v: &Value) -> HashMap<String, f64> {
    v.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), num(v))).collect()).unwrap_or_default()
}

pub fn apply(app: &mut App, text: String) {
    let now = when::now(&app.st);
    app.st.body.fetching = false;
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() < 3 {
        return;
    }
    let (Ok(today), Ok(report), Ok(samples)) = (serde_json::from_str::<Value>(lines[0]), serde_json::from_str::<Value>(lines[1]), serde_json::from_str::<Value>(lines[2])) else {
        return;
    };
    let b = &mut app.st.body;
    b.eaten = numbers(&today["totals"]);
    b.target = numbers(&today["targets"]);
    b.plan = today["goals"]["plan"].as_str().unwrap_or("").to_string();
    b.meals = today["meals"].as_object().map(|o| o.iter().map(|(k, m)| (k.clone(), num(&m["totals"]["kcal"]))).collect()).unwrap_or_default();

    // Phone and watch both count steps: per hour, keep the larger.
    let mut hourly: HashMap<(String, i64), f64> = HashMap::new();
    for s in samples.as_array().into_iter().flatten() {
        let d = s["d"].as_str().unwrap_or("").to_string();
        let h = num(&s["h"]) as i64;
        let e = hourly.entry((d, h)).or_insert(0.0);
        *e = e.max(num(&s["v"]));
    }
    let today_key = when::key(now);
    let mut per_day: HashMap<String, f64> = HashMap::new();
    let mut hours = [0.0; 24];
    for ((d, h), v) in &hourly {
        *per_day.entry(d.clone()).or_insert(0.0) += v;
        if *d == today_key && (0..24).contains(h) {
            hours[*h as usize] = when::js_round(*v);
        }
    }
    b.hours = hours;
    let per = report["per_day"].as_array().cloned().unwrap_or_default();
    b.days = per[per.len().saturating_sub(SPAN)..]
        .iter()
        .map(|d| Day {
            kcal: num(&d["kcal"]),
            protein: num(&d["protein"]),
            logged: num(&d["entries"]) > 0.0,
            steps: when::js_round(d["day"].as_str().and_then(|k| per_day.get(k)).copied().unwrap_or(0.0)),
        })
        .collect();
    b.known = true;
    rings(&mut app.st);
    app.dirty_all();
}

/// The bar's plate and walk rings.
pub fn rings(st: &mut State) {
    let b = &st.body;
    if !b.known {
        st.bar.plate = None;
        st.bar.walk = None;
        return;
    }
    let (have, want) = b.of("kcal");
    st.bar.plate = Some((if want > 0.0 { (have / want) as f32 } else { 0.0 }, if have > want { RED } else { PEACH }));
    st.bar.walk = Some((b.steps() / STEP_GOAL) as f32);
}

pub fn demo(st: &mut State) {
    let b = &mut st.body;
    let set = |pairs: &[(&str, f64)]| pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect::<HashMap<_, _>>();
    b.plan = "cut".into();
    b.target = set(&[("kcal", 1900.0), ("protein", 160.0), ("carbs", 173.0), ("fat", 63.0), ("fiber", 27.0)]);
    b.eaten = set(&[("kcal", 1240.0), ("protein", 104.0), ("carbs", 118.0), ("fat", 38.0), ("fiber", 14.0)]);
    b.meals = set(&[("breakfast", 380.0), ("lunch", 610.0), ("dinner", 0.0), ("snack", 250.0)]);
    b.hours = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 40.0, 310.0, 820.0, 260.0, 120.0, 90.0, 1180.0, 640.0, 150.0, 80.0, 210.0, 1460.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    b.days = (0..SPAN)
        .map(|i| {
            let r = when::hash(&format!("body{i}"));
            Day { kcal: (1500 + r % 800) as f64, protein: (110 + (r >> 8) % 80) as f64, logged: r % 9 != 0, steps: (3000 + (r >> 4) % 10000) as f64 }
        })
        .collect();
    b.known = true;
    b.demo = true;
    rings(st);
}
