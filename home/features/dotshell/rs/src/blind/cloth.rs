// Where every day lies on the curtain's cloth. All of it is one sheet: the
// hours' names, the two days before today, today, and under it the days after
// it for as long as one draws them along. Nothing here knows how far down the
// curtain is: that only decides how much of the sheet is seen.
use super::sky;
use super::STRIP;

/// A thin day (its hours in one band), and one of the six after today, with
/// a line for its names over the band.
pub const THIN: f32 = 28.0;
pub const WIDE: f32 = 56.0;
/// Today's part: from, to.
pub const TODAY: (f32, f32) = (STRIP + 2.0 * THIN, STRIP + 2.0 * THIN + 256.0);
/// The pleats on the hem: five days, a line of dots each.
pub const PLEATS: f32 = 20.0;

/// The seam before day n: where a week begins.
pub fn gap(n: i32) -> f32 {
    if sky::wday(n) == 0 { 4.0 } else { 0.0 }
}

pub fn height(n: i32, today: i32) -> f32 {
    if (today + 1..=today + 6).contains(&n) { WIDE } else { THIN }
}

/// Where day n begins among the days under today: tomorrow at (about) 0, those
/// before it above that.
pub fn top(n: i32, today: i32) -> f32 {
    // From seven days on, and backwards from today, every week is alike.
    let mut y = gap(today + 1);
    if n > today {
        for k in today + 1..n.min(today + 7) {
            y += height(k, today) + gap(k + 1);
        }
        if n > today + 7 {
            y += (n - today - 7) as f32 * THIN + mondays(today + 8, n) as f32 * 4.0;
        }
    } else {
        y -= gap(today + 1) + (today + 1 - n) as f32 * THIN + mondays(n + 1, today) as f32 * 4.0;
    }
    y
}

/// How many Mondays there are from day a to day b, both counted.
fn mondays(a: i32, b: i32) -> i32 {
    if b < a { 0 } else { (sky::monday(b) - sky::monday(a - 1)) / 7 }
}

/// The two days before today, and today: always where they are.
pub fn pinned(n: i32, today: i32) -> Option<(f32, f32)> {
    match today - n {
        0 => Some((TODAY.0, TODAY.1 - TODAY.0)),
        k @ (1 | 2) => Some((TODAY.0 - k as f32 * THIN, THIN)),
        _ => None,
    }
}

/// A row's band (its hours, 28 px) in it: at its foot.
pub fn band((y, h): (f32, f32)) -> f32 {
    y + h - THIN
}

/// The day whose row, seam before it included, covers `y` among the days
/// under today.
pub fn day_at(y: f32, today: i32) -> i32 {
    let mut n = today + 1 + ((y / (THIN + 4.0 / 7.0)).floor() as i32);
    while top(n, today) - gap(n) > y {
        n -= 1;
    }
    while top(n + 1, today) - gap(n + 1) <= y {
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_day_follows_the_one_before() {
        for today in 20_600..20_614 {
            assert_eq!(top(today + 1, today), gap(today + 1));
            for n in today - 800..today + 800 {
                assert_eq!(top(n + 1, today), top(n, today) + height(n, today) + gap(n + 1), "{n} from {today}");
                let y = top(n, today);
                assert_eq!(day_at(y, today), n);
                assert_eq!(day_at(y + height(n, today) - 1.0, today), n);
                assert_eq!(day_at(y - gap(n), today), n);
            }
        }
    }

    #[test]
    fn what_is_seen_first_is_the_last_two_days_and_today() {
        let t = 20_600;
        assert_eq!(pinned(t - 2, t), Some((STRIP, THIN)));
        assert_eq!(pinned(t - 1, t), Some((STRIP + THIN, THIN)));
        assert_eq!(pinned(t, t).unwrap().0, STRIP + 2.0 * THIN);
        assert_eq!(pinned(t + 1, t), None);
        assert_eq!(pinned(t - 3, t), None);
    }
}
