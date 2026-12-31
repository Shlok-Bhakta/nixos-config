// Where every day lies on the curtain's cloth. All of it is one sheet: the
// hours' names, the two days before today, today, and under it the days after
// it for as long as one draws them along. Nothing here knows how far down the
// curtain is: that only decides how much of the sheet is seen. (All in whole
// dots of the grid.)
use super::sky;
use super::STRIP;

/// A day over today, and one under it.
pub const PAST: f32 = 40.0;
pub const ROW: f32 = 44.0;
/// Air over today and under it.
pub const AIR: f32 = 4.0;
/// Today's part: from, to; and where the days under it begin.
pub const TODAY: (f32, f32) = (STRIP + 2.0 * PAST + AIR, STRIP + 2.0 * PAST + AIR + 184.0);
pub const LIST: f32 = TODAY.1 + AIR;

/// The seam before day n: where a week begins.
pub fn gap(n: i32) -> f32 {
    if sky::wday(n) == 0 { 8.0 } else { 0.0 }
}

/// Where day n begins among the days under today: tomorrow at (about) 0, those
/// before it above that.
pub fn top(n: i32, today: i32) -> f32 {
    // (As many seams as Mondays gone by since today.)
    let weeks = (sky::monday(n) - sky::monday(today)) / 7;
    (n - today - 1) as f32 * ROW + weeks as f32 * 8.0
}

/// The two days before today, and today: always where they are.
pub fn pinned(n: i32, today: i32) -> Option<(f32, f32)> {
    match today - n {
        0 => Some((TODAY.0, TODAY.1 - TODAY.0)),
        k @ (1 | 2) => Some((TODAY.0 - AIR - k as f32 * PAST, PAST)),
        _ => None,
    }
}

/// The day whose row, seam before it included, covers `y` among the days
/// under today.
pub fn day_at(y: f32, today: i32) -> i32 {
    let mut n = today + 1 + (y / (ROW + 8.0 / 7.0)).floor() as i32;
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
                assert_eq!(top(n + 1, today), top(n, today) + ROW + gap(n + 1), "{n} from {today}");
                let y = top(n, today);
                assert_eq!(day_at(y, today), n);
                assert_eq!(day_at(y + ROW - 1.0, today), n);
                assert_eq!(day_at(y - gap(n), today), n);
            }
        }
    }

    #[test]
    fn what_is_seen_first_is_the_last_two_days_and_today() {
        let t = 20_600;
        assert_eq!(pinned(t - 2, t), Some((STRIP, PAST)));
        assert_eq!(pinned(t - 1, t), Some((STRIP + PAST, PAST)));
        assert_eq!(pinned(t, t).unwrap().0, STRIP + 2.0 * PAST + AIR);
        assert_eq!(pinned(t + 1, t), None);
        assert_eq!(pinned(t - 3, t), None);
    }
}
