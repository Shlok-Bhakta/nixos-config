// Weather.qml: hourly forecast for the next five days, and each day's sky
// (its weather code, sunrise and sunset). wttr.in places the machine from
// its IP address, then Open-Meteo gives the forecast for that spot. Days and their highs and lows are cut from the hours by this
// machine's clock, so "today" moves on at midnight without a new fetch.
// Fetched in-process over HTTPS (rustls), on a thread of its own.
use crate::app::App;
use crate::art;
use crate::state::State;
use crate::theme::FAHRENHEIT;
use crate::when;
use smithay_client_toolkit::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use std::sync::OnceLock;
use std::time::Duration;

const API: &str = "https://api.open-meteo.com/v1/forecast";

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Status {
    /// Until the first answer.
    #[default]
    Loading,
    Ok,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Seconds since the epoch.
    pub t: i64,
    pub temp: f64,
    /// Chance of rain, %.
    pub rain: f64,
    /// WMO weather code for the hour.
    pub code: i32,
}

/// One day's sky, as the forecast gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// Seconds since the epoch.
    pub sunrise: i64,
    pub sunset: i64,
    /// The day's WMO weather code (its worst weather).
    pub code: i32,
}

#[derive(Default)]
pub struct Weather {
    pub status: Status,
    /// An hour apart.
    pub hourly: Vec<Slot>,
    /// A day apart, from yesterday.
    pub daily: Vec<Sky>,
    pub fetched_temp: i32,
    pub now_code: i32,
    /// Seconds since the epoch.
    pub fetched_at: i64,
    /// Degrees north, once a forecast has said where we are.
    pub latitude: Option<f64>,
    fetching: bool,
    demo: bool,
}

/// What one fetch brings back.
pub struct Forecast {
    hourly: Vec<Slot>,
    daily: Vec<Sky>,
    temp: i32,
    code: i32,
    latitude: f64,
}

impl Weather {
    /// Five days from today, each 24 slots.
    pub fn week(&self, now: i64) -> Vec<[Option<Slot>; 24]> {
        let t = when::local(now);
        let start = when::make(t.year, t.month, t.day, 0);
        let mut out = vec![[None; 24]; 5];
        for s in &self.hourly {
            let d = when::local(s.t);
            let i = when::days_between(start, when::make(d.year, d.month, d.day, 0));
            if (0..5).contains(&i) {
                out[i as usize][d.hour as usize] = Some(*s);
            }
        }
        out
    }

    pub fn hours(&self, now: i64) -> [Option<Slot>; 24] {
        self.week(now)[0]
    }

    /// A forecast that still covers this hour. Once fetches keep failing, an
    /// old one stops counting after three hours.
    pub fn ready(&self, now: i64) -> bool {
        let hour = when::local(now).hour as usize;
        self.hours(now)[hour].is_some() && (self.status != Status::Failed || now - self.fetched_at < 3 * 3600)
    }

    /// The measured temperature while it is fresh, else this hour's forecast.
    pub fn now_temp(&self, now: i64) -> i32 {
        if !self.ready(now) {
            return 0;
        }
        if now - self.fetched_at < 3600 {
            return self.fetched_temp;
        }
        let hour = when::local(now).hour as usize;
        self.hours(now)[hour].map_or(0, |s| when::js_round(s.temp) as i32)
    }
}

pub fn icon(code: i32) -> &'static [&'static str] {
    if code <= 1 {
        art::WXSUN
    } else if code <= 48 {
        art::WXCLOUD
    } else if (71..=77).contains(&code) || code == 85 || code == 86 {
        art::WXSNOW
    } else if code >= 95 {
        art::WXSTORM
    } else {
        art::WXRAIN
    }
}

/// WMO weather code as one word.
pub fn word(code: i32) -> &'static str {
    if code <= 1 {
        "CLEAR"
    } else if code <= 3 {
        "CLOUDY"
    } else if code <= 48 {
        "FOG"
    } else if code <= 57 {
        "DRIZZLE"
    } else if (71..=77).contains(&code) || code == 85 || code == 86 {
        "SNOW"
    } else if code >= 95 {
        "STORM"
    } else if code >= 80 {
        "SHOWERS"
    } else {
        "RAIN"
    }
}

// ---- fetching -------------------------------------------------------------------

type Send = Box<dyn Fn(Option<Forecast>) + std::marker::Send + Sync>;
static SEND: OnceLock<Send> = OnceLock::new();

/// Where fetched forecasts go (back to the main loop).
pub fn start(send: impl Fn(Option<Forecast>) + std::marker::Send + Sync + 'static) {
    let _ = SEND.set(Box::new(send));
}

/// Refetch when the forecast is missing, failed or over half an hour old.
pub fn refresh(st: &mut State) {
    let now = when::now(st);
    let w = &mut st.weather;
    if w.demo || w.fetching || (w.status == Status::Ok && now - w.fetched_at < 30 * 60) {
        return;
    }
    let Some(send) = SEND.get() else { return };
    if !w.ready(now) {
        w.status = Status::Loading;
    }
    w.fetching = true;
    std::thread::spawn(move || send(fetch()));
}

/// An agent with rustls over a pure-Rust crypto provider.
pub fn agent() -> ureq::Agent {
    agent_with(10)
}

/// The same, giving a whole request (body too) `secs` to finish.
pub fn agent_with(secs: u64) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls_graviola::default_provider()))
        .build();
    ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(Duration::from_secs(secs))).build().into()
}

fn get_json(agent: &ureq::Agent, url: &str) -> Option<serde_json::Value> {
    let text = agent.get(url).call().ok()?.body_mut().read_to_string().ok()?;
    serde_json::from_str(&text).ok()
}

fn fetch() -> Option<Forecast> {
    let agent = agent();
    let here = get_json(&agent, "https://wttr.in/?format=j1")?;
    let area = &here["nearest_area"][0];
    let raw = |v: &serde_json::Value| v.as_str().map(String::from).or_else(|| v.as_f64().map(|n| n.to_string()));
    let (lat, lon) = (raw(&area["latitude"])?, raw(&area["longitude"])?);
    // A day either side of the five, in case the forecast's timezone is
    // not this machine's.
    let url = format!(
        "{API}?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code&hourly=temperature_2m,precipitation_probability\
         ,weather_code&daily=weather_code,sunrise,sunset\
         &past_days=1&forecast_days=6&timezone=auto&timeformat=unixtime&temperature_unit={}",
        if FAHRENHEIT { "fahrenheit" } else { "celsius" }
    );
    let j = get_json(&agent, &url)?;
    let h = &j["hourly"];
    let times = h["time"].as_array()?;
    let temps = h["temperature_2m"].as_array()?;
    let rain = h["precipitation_probability"].as_array();
    let codes = h["weather_code"].as_array();
    let hourly = times
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let temp = temps.get(i)?.as_f64()?;
            let r = rain.and_then(|r| r.get(i)).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let code = codes.and_then(|c| c.get(i)).and_then(|v| v.as_i64()).unwrap_or(3) as i32;
            Some(Slot { t: t.as_i64()?, temp, rain: r, code })
        })
        .collect();
    // The days are extras: a forecast without them still counts.
    let d = &j["daily"];
    let col = |k: &str, i: usize| d[k].get(i).and_then(|v| v.as_i64());
    let daily = (0..d["sunrise"].as_array().map_or(0, |a| a.len()))
        .filter_map(|i| Some(Sky { sunrise: col("sunrise", i)?, sunset: col("sunset", i)?, code: col("weather_code", i).unwrap_or(3) as i32 }))
        .collect();
    Some(Forecast {
        hourly,
        daily,
        temp: when::js_round(j["current"]["temperature_2m"].as_f64()?) as i32,
        code: j["current"]["weather_code"].as_i64()? as i32,
        latitude: j["latitude"].as_f64()?,
    })
}

/// A fetch came back (None: it failed).
pub fn apply(app: &mut App, f: Option<Forecast>) {
    let now = when::now(&app.st);
    let w = &mut app.st.weather;
    w.fetching = false;
    match f {
        Some(f) => {
            w.hourly = f.hourly;
            w.daily = f.daily;
            w.fetched_temp = f.temp;
            w.now_code = f.code;
            w.latitude = Some(f.latitude);
            w.fetched_at = now;
            w.status = Status::Ok;
        }
        None => w.status = Status::Failed,
    }
    arm(app);
    app.dirty_all();
}

thread_local! {
    static TIMER: std::cell::Cell<Option<(RegistrationToken, u64)>> = const { std::cell::Cell::new(None) };
}

/// Half-hourly; a failure is retried after a minute. Re-armed when the
/// interval changes, as a QML Timer restarts.
pub fn arm(app: &mut App) {
    let every = if app.st.weather.status == Status::Failed { 60 } else { 30 * 60 };
    if let Some((t, was)) = TIMER.get() {
        if was == every {
            return;
        }
        app.lp.remove(t);
    }
    let t = app.lp.insert_source(Timer::from_duration(Duration::from_secs(every)), move |_, _, app: &mut App| {
        refresh(&mut app.st);
        app.dirty_all();
        TimeoutAction::ToDuration(Duration::from_secs(every))
    });
    TIMER.set(t.ok().map(|t| (t, every)));
}

/// Six days of a mild week: cool nights, warm afternoons, rain midweek.
pub fn demo(st: &mut State) {
    let now = when::now(st);
    let t = when::local(now);
    let start = when::make(t.year, t.month, t.day, 0);
    let mid = [56.0, 51.0, 50.0, 56.0, 60.0, 58.0];
    let swing = [8.0, 6.0, 5.0, 10.0, 10.0, 9.0];
    let mut sample = vec![];
    // Cloudy, two wet days, cloud again, then sun.
    let codes = [3, 61, 63, 3, 0, 1];
    for i in 0..144 {
        let (d, h) = (i / 24, i % 24);
        let rain = if d == 0 && (15..=19).contains(&h) {
            [35.0, 60.0, 85.0, 70.0, 40.0][h - 15]
        } else if d == 1 || d == 2 {
            65.0
        } else {
            5.0
        };
        let temp = mid[d] + swing[d] * ((h as f64 - 15.0) / 12.0 * std::f64::consts::PI).cos();
        sample.push(Slot { t: start + i as i64 * 3600, temp, rain, code: codes[d] });
    }
    // Early December at 35°N: up at 7:05, down at 4:52.
    let daily = (0..6).map(|d| {
        let day = when::make(t.year, t.month, t.day + d, 0);
        Sky { sunrise: day + 7 * 3600 + 5 * 60, sunset: day + 16 * 3600 + 52 * 60, code: codes[d as usize] }
    });
    let w = &mut st.weather;
    w.fetched_temp = when::js_round(sample[t.hour as usize].temp) as i32;
    w.daily = daily.collect();
    w.hourly = sample;
    w.now_code = 3;
    w.fetched_at = now;
    w.latitude = Some(35.0);
    w.status = Status::Ok;
    w.demo = true;
}
