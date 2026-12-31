// Weather.qml: hourly forecast for the next ten days, and each day's sky
// (its weather code, sunrise and sunset). wttr.in places the machine from
// its IP address, then Open-Meteo gives the forecast for that spot. Days and
// their highs and lows are cut from the hours by this machine's clock, so
// "today" moves on at midnight without a new fetch.
// Fetched in-process over HTTPS (rustls), on a thread of its own, every half
// hour: that rides on the clock's regular check, as a timer of its own would
// not count the hours asleep.
use crate::app::App;
use crate::art;
use crate::state::State;
use crate::theme::FAHRENHEIT;
use crate::when;
use std::sync::OnceLock;
use std::time::Duration;

/// Asked for again this often; after a failure; and while it is this young the
/// weather now is what was measured, not what was foretold.
const EVERY: i64 = 30 * 60;
const RETRY: i64 = 60;
const FRESH: i64 = 3600;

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
    /// Chance of rain in the hour that begins here, %.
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
    /// The sky as last measured (`code_now` knows how old that is).
    pub now_code: i32,
    /// Seconds since the epoch.
    pub fetched_at: i64,
    /// Degrees north, once a forecast has said where we are.
    pub latitude: Option<f64>,
    /// Degrees east.
    pub longitude: Option<f64>,
    /// When it was last asked for.
    tried: i64,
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
    longitude: Option<f64>,
}

impl Weather {
    /// The hour a moment is in, where the forecast has it.
    fn hour(&self, now: i64) -> Option<&Slot> {
        self.hourly.iter().find(|s| (s.t..s.t + 3600).contains(&now))
    }

    /// A forecast that still covers this hour. Once fetches keep failing, an
    /// old one stops counting after three hours.
    pub fn ready(&self, now: i64) -> bool {
        self.hour(now).is_some() && (self.status != Status::Failed || now - self.fetched_at < 3 * 3600)
    }

    /// The measured temperature while it is fresh, else this hour's forecast.
    pub fn now_temp(&self, now: i64) -> i32 {
        if !self.ready(now) {
            return 0;
        }
        if now - self.fetched_at < FRESH {
            return self.fetched_temp;
        }
        self.hour(now).map_or(0, |s| when::js_round(s.temp) as i32)
    }

    /// The sky now (a WMO code), as measured or as foretold, from the same of
    /// the two as `now_temp`.
    pub fn code_now(&self, now: i64) -> i32 {
        if now - self.fetched_at < FRESH {
            return self.now_code;
        }
        self.hour(now).map_or(self.now_code, |s| s.code)
    }
}

pub fn icon(code: i32) -> &'static [&'static str] {
    if code <= 1 {
        art::WXSUN
    } else if code <= 48 {
        art::WXCLOUD
    } else if crate::blind::sky::snowy(code) {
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
    } else if crate::blind::sky::snowy(code) {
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
    if w.demo || w.fetching || (w.status == Status::Ok && now - w.fetched_at < EVERY) {
        return;
    }
    let Some(send) = SEND.get() else { return };
    if !w.ready(now) {
        w.status = Status::Loading;
    }
    (w.fetching, w.tried) = (true, now);
    std::thread::spawn(move || send(fetch()));
}

/// The clock's regular check. (After a failure not at every one of them.)
pub fn tick(app: &mut App) {
    let now = when::now(&app.st);
    let w = &app.st.weather;
    if w.status != Status::Failed || !(0..RETRY).contains(&(now - w.tried)) {
        refresh(&mut app.st);
    }
}

/// Another time zone: likely another place, so what is known is of the last one.
pub fn rezone(app: &mut App) {
    app.st.weather.fetched_at = 0;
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
    // Yesterday too, and a day more than the week and its midnight need, in
    // case the forecast's timezone is not this machine's.
    let url = format!(
        "{API}?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code&hourly=temperature_2m,precipitation_probability\
         ,weather_code&daily=weather_code,sunrise,sunset\
         &past_days=1&forecast_days=10&timezone=auto&timeformat=unixtime&temperature_unit={}",
        if FAHRENHEIT { "fahrenheit" } else { "celsius" }
    );
    read(&get_json(&agent, &url)?)
}

fn read(j: &serde_json::Value) -> Option<Forecast> {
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
            // (They give the chance for the hour that ends then: that of the
            // hour which begins is with the next.)
            let r = rain.and_then(|r| r.get(i + 1).or(r.get(i))).and_then(|v| v.as_f64()).unwrap_or(0.0);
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
        longitude: j["longitude"].as_f64(),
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
            (w.latitude, w.longitude) = (Some(f.latitude), f.longitude);
            w.fetched_at = now;
            w.status = Status::Ok;
        }
        None => w.status = Status::Failed,
    }
    app.dirty_all();
}

/// Six days of a mild week: cool nights, warm afternoons, rain midweek.
pub fn demo(st: &mut State) {
    let now = when::now(st);
    let t = when::local(now);
    let start = when::make(t.year, t.month, t.day, 0);
    let mid = [56.0, 51.0, 50.0, 56.0, 60.0, 58.0];
    let swing = [8.0, 6.0, 5.0, 10.0, 10.0, 9.0];
    let mut sample = vec![];
    // Cloudy with a wet evening, two wet days, cloud again, then sun.
    let codes = [3, 61, 63, 3, 0, 1];
    for i in 0..144 {
        let (d, h) = (i / 24, i % 24);
        let wet = d == 0 && (16..=18).contains(&h);
        let rain = if d == 0 && (15..=19).contains(&h) {
            [35.0, 60.0, 85.0, 70.0, 40.0][h - 15]
        } else if d == 1 || d == 2 {
            65.0
        } else {
            5.0
        };
        let temp = mid[d] + swing[d] * ((h as f64 - 15.0) / 12.0 * std::f64::consts::PI).cos();
        sample.push(Slot { t: start + i as i64 * 3600, temp, rain, code: if wet { 61 } else { codes[d] } });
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
    // (Its days after these: by the middle of the time zone.)
    (w.latitude, w.longitude) = (Some(35.0), None);
    w.status = Status::Ok;
    w.demo = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blind::sky;

    /// A forecast as Open-Meteo writes it, from midnight yesterday: dry, but
    /// for what is said of an hour of today.
    fn answer(today: i32, wet: &[(usize, u8, i32)]) -> serde_json::Value {
        let from = sky::midnight(today - 1);
        let n = 11 * 24;
        let (mut rain, mut code) = (vec![0; n], vec![1; n]);
        for &(h, r, c) in wet {
            (rain[24 + h], code[24 + h]) = (r, c);
        }
        serde_json::json!({
            "latitude": 41.9, "longitude": -87.6,
            "current": {"temperature_2m": 50.4, "weather_code": 3},
            "hourly": {"time": (0..n as i64).map(|i| from + i * 3600).collect::<Vec<_>>(), "temperature_2m": (0..n).map(|i| i % 24).collect::<Vec<_>>(), "precipitation_probability": rain, "weather_code": code},
            "daily": {"weather_code": vec![61; 11], "sunrise": (0..11).map(|i| sky::midnight(today - 1 + i) + 7 * 3600).collect::<Vec<_>>(), "sunset": (0..11).map(|i| sky::midnight(today - 1 + i) + 17 * 3600).collect::<Vec<_>>()},
        })
    }

    fn there(wet: &[(usize, u8, i32)]) -> (State, i32) {
        let now = when::make(2026, 11, 4, 9);
        let today = sky::day_of(now);
        let f = read(&answer(today, wet)).unwrap();
        let mut st = State { fixed_now: Some(now), ..Default::default() };
        let w = &mut st.weather;
        (w.hourly, w.daily, w.fetched_temp, w.now_code) = (f.hourly, f.daily, f.temp, f.code);
        (w.latitude, w.longitude, w.fetched_at, w.status) = (Some(f.latitude), f.longitude, now, Status::Ok);
        (st, today)
    }

    #[test]
    fn an_hour_has_its_own_sky_and_chance() {
        // (80% for the hour that ends at five: it rains from four.)
        let (st, today) = there(&[(16, 10, 3), (17, 80, 61), (18, 40, 61)]);
        let wx = sky::Day::get(&st, today, None).wx.unwrap();
        // (A day's hours are counted from 5 AM.)
        assert_eq!((wx.chance[10], wx.chance[11], wx.chance[12], wx.chance[13]), (10, 80, 40, 0));
        assert_eq!((wx.codes[11], wx.codes[12]), (Some(3), Some(61)));
        assert_eq!((0..24).filter(|&h| wx.falls_in(h)).collect::<Vec<_>>(), [11, 12]);
        assert_eq!(wx.code, 61, "the day's own sky stays the day's");
        assert_eq!((wx.lo, wx.hi), (0, 23));
        // Ten days, today the first.
        assert!(sky::Day::get(&st, today + 9, None).wx.is_some() && sky::Day::get(&st, today + 10, None).wx.is_none());
    }

    #[test]
    fn what_was_measured_gives_way_to_what_was_foretold() {
        let (st, _) = there(&[(11, 0, 95)]);
        let (w, now) = (&st.weather, st.fixed_now.unwrap());
        assert_eq!((w.code_now(now), w.now_temp(now)), (3, 50));
        // Two hours on, nothing new since: both by the hour's forecast.
        assert_eq!((w.code_now(now + 7200), w.now_temp(now + 7200)), (95, 11));
        assert!(!w.ready(now + 30 * 86400));
    }

    #[test]
    fn the_sun_goes_on_past_the_forecast_without_a_step() {
        // (The days foretold are real ones for a place well off the middle of
        // its zone, which the days after them have to be worked out for too.)
        let (mut st, today) = there(&[]);
        let noon = sky::midnight(today) + 12 * 3600;
        let offset = (when::local(noon).hour as i64 * 3600) - noon.rem_euclid(86400);
        st.weather.longitude = Some(offset as f64 / 240.0 - 6.0);
        for (i, d) in st.weather.daily.iter_mut().enumerate() {
            let n = today - 1 + i as i32;
            (d.sunrise, d.sunset) = sky::daylight(n, sky::midnight(n) + 12 * 3600, 41.9, st.weather.longitude.unwrap());
        }
        let (last, next) = (sky::sun(&st, today + 9), sky::sun(&st, today + 10));
        assert!((last.0 - next.0).abs() <= 2 && (last.1 - next.1).abs() <= 2, "{last:?} {next:?}");
        assert!(last.0 > 6 * 60 && last.1 < 18 * 60);
    }
}
