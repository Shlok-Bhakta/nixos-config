// The clock is a twelve-hour strip. The skyline is seeded by column so
// scrubbing changes the sky and the forecast without moving the buildings.
use super::clock::{clock_time, when_label, Clock};
use super::phase::*;
use crate::{
    art,
    state::State,
    ui::{
        dots::{text_sized, text_sized_w},
        draw::Rgba,
        fill, rrect,
        text::Style,
        Ui,
    },
    weather, when,
};

const MONTH: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const NEXT: &[&str] = &["#...", ".#..", "..#.", "...#", "..#.", ".#..", "#..."];

fn center(ui: &mut Ui, x: f32, y: f32, s: &str, size: f32, c: Rgba, bold: bool) {
    let st = Style::new(size, c).phase(bold);
    let w = ui.measure(s, st, None).0;
    ui.label((x - w * 0.5).round(), y, s, st, None);
}

fn hash(x: u32, y: u32) -> u32 {
    let v = (x * 173 + y * 983 + 31).wrapping_mul(0x9e3779b9);
    let v = (v ^ (v >> 16)).wrapping_mul(0x85ebca6b);
    v ^ (v >> 13)
}

fn sky(ui: &mut Ui, x: f32, y: f32, hour: f32) {
    ui.paint(|pm, _| {
        let mut field = Vec::with_capacity(4800);
        let day = (1.0 - ((hour - 12.).abs() - 5.) / 2.).clamp(0., 1.);
        let center = 505. + (hour * std::f32::consts::PI / 12.).sin() * 38.;
        let altitude = 47. + ((hour % 12. - 6.) / 6.).abs() * 20.;
        rrect(
            pm,
            x,
            y,
            628.,
            197.,
            12.,
            mix(INK, Rgba::hex(0x1e1935), day),
        );
        fill(pm, x, y + 150., 628., 48., INK);
        for i in 0..125 {
            let dx = 4. + i as f32 * 5.;
            let roof = 7 + hash(i / 3, 3) % 10;
            for j in 0..39 {
                let dy = 194. - j as f32 * 5.;
                let v = hash(i, j);
                let a = dx - center;
                let b = dy - altitude;
                let (r, c) = if j < roof && i % 3 != 2 {
                    if v % 12 == 0 {
                        (2., GOLD)
                    } else {
                        (
                            1.9,
                            mix(
                                Rgba::hex(0x302948),
                                Rgba::hex(0x8467a7),
                                (v % 100) as f32 / 100.,
                            ),
                        )
                    }
                } else if a * a + b * b < 33. * 33.
                    && (day > 0.5 || (a + 13.).powi(2) + (b + 10.).powi(2) > 31. * 31.)
                {
                    (2.22, GOLD)
                } else if j < 6 + hash(i / 5, 6) % 6 {
                    (1.8, Rgba::hex(0x3a3256))
                } else if dx > 277. && v % 31 == 0 {
                    (
                        if v % 4 == 0 { 1.6 } else { 1.15 },
                        mix(LILAC, GOLD, (v % 29) as f32 / 28.).a(1. - day * 0.66),
                    )
                } else if dx > 245. && dx < 617. && dy > 6. {
                    (0.7, Rgba::hex(0x342b4a))
                } else {
                    continue;
                };
                field.push(pt(dx, dy, r, c));
            }
        }
        draw(pm, x, y, &field);
        // A soft halo around the small cluster of sun/moon dots.
        let halo = field
            .iter()
            .filter(|d| d.r > 2.1)
            .map(|d| (x + d.x - 2., y + d.y - 2.))
            .collect::<Vec<_>>();
        crate::ui::draw::dots(pm, &halo, 4., GOLD.a(0.45), 4., 1);
    });
}

impl Clock {
    pub(super) fn compact(&self, ui: &mut Ui, st: &State) {
        let (x, y) = (ui.x - 16., ui.y - 16.);
        ui.advance(408.);
        if ui.pm.is_none() {
            return;
        }
        let now = when::now(st);
        let t = when::local(now);
        let base = now - i64::from(t.min) * 60 - now.rem_euclid(60);
        let at = self.preview.map_or(now, |q| base + i64::from(q) * 900);
        let shown = when::local(at);
        sky(ui, x, y, shown.hour as f32 + shown.min as f32 / 60.);
        let (clock, period) = clock_time(at);
        ui.paint(|pm, _| {
            text_sized(
                pm,
                x + 24.,
                y + 22.,
                &clock,
                5.,
                2.,
                if self.preview.is_some() { GOLD } else { FG },
                1.7,
                1,
            )
        });
        label(
            ui,
            x + 34. + text_sized_w(&clock, 5., 2.),
            y + 59.,
            60.,
            period,
            15.,
            FG,
            true,
        );
        let w = &st.weather;
        let info = if !w.ready(now) {
            if w.status == weather::Status::Loading {
                "Loading forecast".into()
            } else {
                "Forecast unavailable".into()
            }
        } else if self.preview.is_some() {
            w.hourly
                .iter()
                .find(|s| s.t <= at && at < s.t + 3600)
                .map_or_else(
                    || "Forecast unavailable".into(),
                    |s| {
                        format!(
                            "{:.0}°{}  ·  {:.0}% chance of rain",
                            s.temp,
                            weather::unit(),
                            s.rain
                        )
                    },
                )
        } else {
            let word = weather::word(w.now_code);
            format!(
                "{}°{}  ·  {}{}",
                w.now_temp(now),
                weather::unit(),
                &word[..1],
                word[1..].to_lowercase()
            )
        };
        label(ui, x + 24., y + 87., 327., &info, 15., MUT, false);
        let index = self.preview.map_or(t.min as f32 / 15., |v| v as f32);
        ui.paint(|pm, _| {
            let mut axis = Vec::with_capacity(50);
            for i in 0..=48 {
                let r = if i % 4 == 0 { 2.3 } else { 1.35 };
                axis.push(pt(
                    i as f32 * 12.,
                    0.,
                    r,
                    if (i as f32) < index {
                        GOLD
                    } else if i % 4 == 0 {
                        MUT
                    } else {
                        DIM
                    },
                ));
            }
            axis.push(pt(index * 12., 0., 5., GOLD));
            draw(pm, x + 26., y + 212., &axis);
        });
        for i in 0..=4 {
            let h = when::local(base + i * 10800).hour;
            let time = if crate::theme::CLOCK24 {
                format!("{h:02}:00")
            } else {
                format!("{} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" })
            };
            center(
                ui,
                x + 26. + i as f32 * 144.,
                y + 224.,
                &time,
                13.,
                MUT,
                false,
            );
        }
        ui.hit(x + 26., y + 4., 576., 244., "drag:sky");
        let date = self.selected.map_or(t, |(a, b, c)| when::date(a, b, c));
        let start = date.day - (date.wday + 6) % 7;
        label(
            ui,
            x + 24.,
            y + 265.,
            225.,
            &format!("{} {}", MONTH[date.month as usize], date.year),
            17.,
            FG,
            true,
        );
        ui.hit(x + 16., y + 254., 220., 43., "today");
        label(
            ui,
            x + 353.,
            y + 267.,
            144.,
            "Month & timers",
            14.,
            if ui.hovered(x + 342., y + 254., 144., 42.) {
                GOLD
            } else {
                MUT
            },
            false,
        );
        ui.hit(x + 342., y + 254., 144., 42., "expand");
        for (dx, icon_shape, key) in [(548., art::BACK, "earlier"), (589., NEXT, "later")] {
            let hot = ui.hovered(x + dx - 20., y + 254., 40., 42.);
            icon(
                ui,
                x + dx,
                y + 275.,
                icon_shape,
                2.7,
                if hot { GOLD } else { FG },
                0.,
            );
            ui.hit(x + dx - 20., y + 254., 40., 42., key);
        }
        let cal = &st.calendar;
        let mut points = vec![];
        for (i, name) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .iter()
            .enumerate()
        {
            let d = when::date(date.year, date.month, start + i as i32);
            let from = when::make(d.year, d.month, d.day, 0);
            let to = when::make(d.year, d.month, d.day + 1, 0);
            let dx = x + 20. + i as f32 * 84.;
            let hot = ui.hovered(dx, y + 303., 84., 59.);
            let picked = d.day == date.day && d.month == date.month && d.year == date.year;
            let today = from <= now && now < to;
            if picked || hot {
                ui.paint(|pm, _| {
                    rrect(
                        pm,
                        dx + 2.,
                        y + 303.,
                        80.,
                        59.,
                        7.,
                        LILAC.a(if picked { 0.14 } else { 0.07 }),
                    )
                })
            }
            ui.hit(
                dx,
                y + 303.,
                84.,
                59.,
                format!("day:{}:{}:{}", d.year, d.month, d.day),
            );
            let color = if today { GOLD } else { FG };
            center(
                ui,
                dx + 42.,
                y + 308.,
                name,
                13.,
                if picked { color } else { MUT },
                false,
            );
            center(ui, dx + 42., y + 327., &d.day.to_string(), 18., color, true);
            let events = cal.day(from, to);
            let count = events.len().min(3);
            for (j, e) in events.iter().take(count).enumerate() {
                points.push(pt(
                    dx + 42. + (j as f32 - (count - 1) as f32 / 2.) * 7.,
                    y + 355.,
                    2.2,
                    if picked { GOLD } else { cal.color(e) },
                ));
            }
        }
        ui.paint(|pm, _| {
            draw(pm, 0., 0., &points);
            fill(pm, x + 23., y + 376., 582., 1., FG.a(0.11));
        });
        let from = when::make(date.year, date.month, date.day, 0);
        let events = cal.day(from, when::make(date.year, date.month, date.day + 1, 0));
        if let Some(e) = events
            .iter()
            .find(|e| e.end >= now)
            .or_else(|| events.first())
        {
            let (time, suffix) = when_label(e, now, from, Some(from));
            let prefix = format!("{time} {suffix}");
            let tw = ui
                .measure(&prefix, Style::new(14., GOLD).phase(false), None)
                .0
                + 16.;
            label(ui, x + 24., y + 396., tw, &prefix, 14., GOLD, false);
            let place = if events.len() > 1 {
                format!("{} events", events.len())
            } else {
                e.location.split(',').next().unwrap_or("").to_string()
            };
            let pw = ui
                .measure(&place, Style::new(14., MUT).phase(false), Some(157.))
                .0;
            label(
                ui,
                x + 24. + tw,
                y + 395.,
                562. - pw - tw,
                &e.title,
                15.,
                FG,
                true,
            );
            label(ui, x + 603. - pw, y + 396., 157., &place, 14., MUT, false);
        } else {
            label(
                ui,
                x + 24.,
                y + 396.,
                544.,
                if cal.shown() {
                    "No events scheduled"
                } else {
                    "Forecast, calendar & timers"
                },
                14.,
                MUT,
                false,
            );
            icon(ui, x + 589., y + 405., NEXT, 2.2, MUT, 0.);
        }
        ui.hit(x + 14., y + 379., 600., 55., "expand");
    }
    pub(super) fn week(&mut self, dir: i32, st: &State) {
        let now = when::local(when::now(st));
        let (y, m, d) = self.selected.unwrap_or((now.year, now.month, now.day));
        let dst = when::date(y, m, d + 7 * dir);
        self.selected = Some((dst.year, dst.month, dst.day));
        self.offset = (dst.year - now.year) * 12 + dst.month - now.month;
    }
}
