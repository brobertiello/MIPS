//! Local time of day for the UI ("10:42", "today 10:41", "2 min ago"), PLAN D2.
//!
//! The formatting is pure and works on a fixed UTC offset ([`Offset`], the
//! `*_at` functions), so it is tested without a time zone. The local
//! functions of PLAN §3 C4 ([`hh_mm`], [`day_label`], …) look the offset up
//! with [`local_offset`] and return `None` when it is unknown; callers then
//! fall back to [`ago`], which needs no time zone.
//!
//! [`local_offset`] is the one place that reads the OS time zone, through
//! `chrono` (features `clock`, `std`; PLAN D2).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A UTC offset in seconds east of Greenwich (UTC+2 is `Offset(7200)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offset(pub i32);

/// The local time zone's offset at `t`, or `None` when it is unknown.
pub fn local_offset(t: SystemTime) -> Option<Offset> {
    use chrono::TimeZone;
    let utc = chrono::DateTime::<chrono::Utc>::from(t).naive_utc();
    Some(Offset(chrono::Local.offset_from_utc_datetime(&utc).local_minus_utc()))
}

/// `"10:42"` in local time; `None` when the local offset is unknown.
pub fn hh_mm(t: SystemTime) -> Option<String> {
    Some(hh_mm_at(t, local_offset(t)?))
}

/// `"10:42:07"` in local time; `None` when the local offset is unknown.
pub fn hh_mm_ss(t: SystemTime) -> Option<String> {
    Some(hh_mm_ss_at(t, local_offset(t)?))
}

/// `(hour, minute, second)` in local time; `None` when the local offset is unknown.
#[cfg(test)]
pub fn local_hms(t: SystemTime) -> Option<(u8, u8, u8)> {
    Some(hms_at(t, local_offset(t)?))
}

/// `"today 10:41"`, `"yesterday"` or `"Mar 3"`; `None` when the local offset is unknown.
pub fn day_label(t: SystemTime, now: SystemTime) -> Option<String> {
    Some(day_label_at(t, now, local_offset(t)?, local_offset(now)?))
}

/// `"just now"`, `"2 min ago"`, `"3 h ago"`, `"1 day ago"` or `"2 days ago"`.
/// A time in the future (a clock that moved back) is "just now".
pub fn ago(t: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(t).unwrap_or(Duration::ZERO).as_secs();
    match secs {
        0..60 => "just now".to_string(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => match secs / 86_400 {
            1 => "1 day ago".to_string(),
            days => format!("{days} days ago"),
        },
    }
}

/// A calendar date and time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    /// 1 … 12.
    pub month: u8,
    /// 1 … 31.
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Seconds since the Unix epoch (negative before 1970).
fn unix_secs(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => {
            -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX) - i64::from(e.duration().subsec_nanos() > 0)
        }
    }
}

/// The days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: u8, day: u8) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a day number since 1970-01-01 (H. Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The calendar date and time of `t` at a fixed offset.
pub fn civil_at(t: SystemTime, offset: Offset) -> Civil {
    let local = unix_secs(t).saturating_add(i64::from(offset.0));
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Civil { year, month, day, hour: (secs / 3600) as u8, minute: (secs % 3600 / 60) as u8, second: (secs % 60) as u8 }
}

/// `(hour, minute, second)` of `t` at a fixed offset.
pub fn hms_at(t: SystemTime, offset: Offset) -> (u8, u8, u8) {
    let c = civil_at(t, offset);
    (c.hour, c.minute, c.second)
}

/// `"10:42"` at a fixed offset.
pub fn hh_mm_at(t: SystemTime, offset: Offset) -> String {
    let (h, m, _) = hms_at(t, offset);
    format!("{h:02}:{m:02}")
}

/// `"10:42:07"` at a fixed offset.
pub fn hh_mm_ss_at(t: SystemTime, offset: Offset) -> String {
    let (h, m, s) = hms_at(t, offset);
    format!("{h:02}:{m:02}:{s:02}")
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `"today 10:41"` when `t` falls on the same local day as `now`, `"yesterday"`
/// on the day before, else `"Mar 3"` (WA §3.3.9 recent files). Each instant
/// uses its own offset, so a daylight-saving change in between is handled.
pub fn day_label_at(t: SystemTime, now: SystemTime, t_offset: Offset, now_offset: Offset) -> String {
    let c = civil_at(t, t_offset);
    let n = civil_at(now, now_offset);
    let day = days_from_civil(c.year, c.month, c.day);
    let today = days_from_civil(n.year, n.month, n.day);
    if day == today {
        format!("today {:02}:{:02}", c.hour, c.minute)
    } else if day + 1 == today {
        "yesterday".to_string()
    } else {
        format!("{} {}", MONTHS[usize::from(c.month - 1)], c.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The instant of a UTC date and time.
    fn utc(year: i64, month: u8, day: u8, h: u64, m: u64, s: u64) -> SystemTime {
        let days = days_from_civil(year, month, day);
        let secs = u64::try_from(days).expect("after 1970") * 86_400 + h * 3600 + m * 60 + s;
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    const UTC: Offset = Offset(0);
    const CEST: Offset = Offset(2 * 3600);
    const NEW_YORK: Offset = Offset(-5 * 3600);
    const INDIA: Offset = Offset(5 * 3600 + 30 * 60);

    #[test]
    fn calendar_round_trips() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        for days in (-800_000..800_000).step_by(997) {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        // Leap days.
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 28) + 1), (2024, 2, 29));
        assert_eq!(civil_from_days(days_from_civil(2100, 2, 28) + 1), (2100, 3, 1));
        assert_eq!(civil_at(UNIX_EPOCH - Duration::from_secs(1), UTC).second, 59);
    }

    #[test]
    fn time_of_day_at_fixed_offsets() {
        let t = utc(2026, 10, 30, 8, 42, 7);
        assert_eq!(hh_mm_at(t, UTC), "08:42");
        assert_eq!(hh_mm_at(t, CEST), "10:42");
        assert_eq!(hh_mm_ss_at(t, CEST), "10:42:07");
        assert_eq!(hms_at(t, NEW_YORK), (3, 42, 7));
        assert_eq!(hh_mm_at(t, INDIA), "14:12");
        // Crossing midnight moves the date too.
        let c = civil_at(utc(2026, 1, 1, 2, 0, 0), NEW_YORK);
        assert_eq!((c.year, c.month, c.day, c.hour), (2025, 12, 31, 21));
    }

    #[test]
    fn day_labels() {
        let now = utc(2026, 10, 30, 12, 0, 0);
        assert_eq!(day_label_at(utc(2026, 10, 30, 8, 41, 0), now, CEST, CEST), "today 10:41");
        assert_eq!(day_label_at(utc(2026, 10, 29, 23, 0, 0), now, UTC, UTC), "yesterday");
        // 23:00 UTC on the 29th is already the 30th in CEST.
        assert_eq!(day_label_at(utc(2026, 10, 29, 23, 0, 0), now, CEST, CEST), "today 01:00");
        assert_eq!(day_label_at(utc(2026, 3, 3, 12, 0, 0), now, UTC, UTC), "Mar 3");
        assert_eq!(day_label_at(utc(2025, 12, 25, 12, 0, 0), now, UTC, UTC), "Dec 25");
        // Each instant uses its own offset (summer time ended in between).
        assert_eq!(
            day_label_at(utc(2026, 10, 30, 22, 30, 0), utc(2026, 10, 31, 9, 0, 0), CEST, Offset(3600)),
            "today 00:30"
        );
    }

    #[test]
    fn ago_is_relative() {
        let now = utc(2026, 10, 30, 12, 0, 0);
        let before = |secs: u64| now - Duration::from_secs(secs);
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(before(59), now), "just now");
        assert_eq!(ago(before(120), now), "2 min ago");
        assert_eq!(ago(before(3599), now), "59 min ago");
        assert_eq!(ago(before(3 * 3600 + 5), now), "3 h ago");
        assert_eq!(ago(before(86_400), now), "1 day ago");
        assert_eq!(ago(before(2 * 86_400 + 10), now), "2 days ago");
        assert_eq!(ago(now + Duration::from_secs(30), now), "just now");
    }

    #[test]
    fn local_functions_need_the_offset() {
        let now = SystemTime::now();
        // Without a time-zone source every local function says "unknown"; with one they agree with the `_at` forms.
        match local_offset(now) {
            None => {
                assert_eq!((hh_mm(now), hh_mm_ss(now), local_hms(now), day_label(now, now)), (None, None, None, None));
            }
            Some(off) => {
                assert_eq!(hh_mm(now), Some(hh_mm_at(now, off)));
                assert_eq!(day_label(now, now).as_deref().map(|s| s.starts_with("today ")), Some(true));
            }
        }
        assert_eq!(ago(now, now), "just now");
    }

    #[test]
    fn the_os_time_zone_is_read() {
        let off = local_offset(SystemTime::now()).expect("chrono reads the local offset");
        assert!(off.0.abs() <= 14 * 3600, "{off:?}");
    }
}
