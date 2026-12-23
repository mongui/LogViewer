//! Log dates for the range filter: they are converted to milliseconds (since
//! 1970, without time zone: the time as it appears in the log) so they can
//! be compared. Formats: `2026-09-30 11:57:12`, `2026/09/30 11:57:12:206`,
//! `2026-09-30T11:57:12.123Z` and Apache's `30/Sep/2026:11:57:12`.

use std::sync::LazyLock;

use regex::Regex;

static ISO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\d{4})[-/](\d{2})[-/](\d{2})[ T](\d{2}):(\d{2})(?::(\d{2})(?:[.,:](\d{1,9}))?)?")
        .unwrap()
});
static APACHE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{2})/([A-Za-z]{3})/(\d{4}):(\d{2}):(\d{2}):(\d{2})").unwrap());
/// What the user types: a date and, optionally, hours, minutes, seconds.
static BOUND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(\d{4})[-/](\d{2})[-/](\d{2})(?:[ T](\d{2})(?::(\d{2})(?::(\d{2}))?)?)?\s*$")
        .unwrap()
});

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Days since 1970-01-01 (Gregorian calendar).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn to_ms(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64, ms: i64) -> Option<i64> {
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some((((days_from_civil(y, mo, d) * 24 + h) * 60 + mi) * 60 + s) * 1000 + ms)
}

/// Date of a log cell in milliseconds, if the format is recognized.
pub fn parse(text: &str) -> Option<i64> {
    let num = |s: Option<regex::Match>| s.map_or(Some(0), |m| m.as_str().parse::<i64>().ok());
    if let Some(c) = ISO.captures(text) {
        // Fraction: only the milliseconds (first 3 digits).
        let ms = c.get(7).map_or(0, |m| {
            let f = format!("{:0<3}", &m.as_str()[..m.as_str().len().min(3)]);
            f.parse().unwrap_or(0)
        });
        return to_ms(
            num(c.get(1))?,
            num(c.get(2))?,
            num(c.get(3))?,
            num(c.get(4))?,
            num(c.get(5))?,
            num(c.get(6))?,
            ms,
        );
    }
    let c = APACHE.captures(text)?;
    let mon = c[2].to_lowercase();
    let mo = MONTHS.iter().position(|m| *m == mon)? as i64 + 1;
    to_ms(
        c[3].parse().ok()?,
        mo,
        c[1].parse().ok()?,
        c[4].parse().ok()?,
        c[5].parse().ok()?,
        c[6].parse().ok()?,
        0,
    )
}

/// Bound typed by the user (`YYYY-MM-DD [HH[:MM[:SS]]]`). `end`: it is the
/// "to" bound, so whatever is missing is filled up to the end of the period
/// (`2026-09-30` = up to 23:59:59.999 of that day). Empty or invalid: `None`.
pub fn parse_bound(text: &str, end: bool) -> Option<i64> {
    let c = BOUND.captures(text)?;
    let get = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<i64>().ok());
    let (y, mo, d) = (get(1)?, get(2)?, get(3)?);
    let (h, mi, s) = (get(4), get(5), get(6));
    let fill = |v: Option<i64>, max: i64| v.unwrap_or(if end { max } else { 0 });
    // Everything from the first missing field on goes to the end of the period.
    let (h, mi, s) = match (h, mi, s) {
        (None, _, _) => (fill(None, 23), fill(None, 59), fill(None, 59)),
        (Some(h), None, _) => (h, fill(None, 59), fill(None, 59)),
        (Some(h), Some(mi), s) => (h, mi, fill(s, 59)),
    };
    to_ms(y, mo, d, h, mi, s, if end { 999 } else { 0 })
}

/// Current local time in milliseconds (same system as `parse`).
#[cfg(windows)]
pub fn now_local() -> i64 {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime fills in the structure it is given.
    let st = unsafe {
        let mut st = std::mem::zeroed();
        GetLocalTime(&mut st);
        st
    };
    to_ms(
        st.wYear as i64,
        st.wMonth as i64,
        st.wDay as i64,
        st.wHour as i64,
        st.wMinute as i64,
        st.wSecond as i64,
        st.wMilliseconds as i64,
    )
    .unwrap_or(0)
}

/// Current local time in milliseconds (same system as `parse`).
#[cfg(unix)]
pub fn now_local() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    // SAFETY: `localtime_r` only writes into the `tm` it is given.
    let offset = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            0
        } else {
            tm.tm_gmtoff
        }
    };
    now.as_millis() as i64 + offset * 1000
}

/// Current time (UTC: no time zone on other systems).
#[cfg(not(any(windows, unix)))]
pub fn now_local() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Minutes as short text: `15 min`, `2 h`, `1 d`.
pub fn short_duration(mins: u64) -> String {
    if mins > 0 && mins.is_multiple_of(1440) {
        format!("{} d", mins / 1440)
    } else if mins > 0 && mins.is_multiple_of(60) {
        format!("{} h", mins / 60)
    } else {
        format!("{mins} min")
    }
}

/// Milliseconds as `YYYY-MM-DD HH:MM:SS` (to fill in the fields).
pub fn format(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Inverse of `days_from_civil`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_formats_and_bounds() {
        let a = parse("2026/09/30 11:57:12:206").unwrap();
        let b = parse("2026-09-30T11:57:12.206Z").unwrap();
        assert_eq!(a, b);
        assert_eq!(parse("2026-09-30 11:57:12").unwrap() + 206, a);
        assert_eq!(parse("30/Sep/2026:11:57:12 +0200").unwrap() + 206, a);
        assert_eq!(parse("no date"), None);
        assert_eq!(format(a), "2026-09-30 11:57:12");
        // Bounds: the "to" bound reaches the end of the period.
        let day_start = parse_bound("2026-09-30", false).unwrap();
        let day_end = parse_bound("2026-09-30", true).unwrap();
        assert_eq!(format(day_start), "2026-09-30 00:00:00");
        assert_eq!(format(day_end), "2026-09-30 23:59:59");
        assert!(day_start < a && a < day_end);
        assert_eq!(
            format(parse_bound("2026-09-30 11", true).unwrap()),
            "2026-09-30 11:59:59"
        );
        assert_eq!(
            format(parse_bound("2026-09-30 11:57", false).unwrap()),
            "2026-09-30 11:57:00"
        );
        assert_eq!(parse_bound("30-09-2026", false), None);
        assert_eq!(parse_bound("", false), None);
    }
}
