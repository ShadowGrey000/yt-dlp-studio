//! Start times for scheduled downloads.

const DAY: u64 = 24 * 60 * 60;

/// Reads a 24-hour time such as `2:30` or `23:05` as seconds after midnight.
pub fn parse_clock(text: &str) -> Option<u64> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let digits = |s: &str, max_len: usize| {
        (!s.is_empty() && s.len() <= max_len && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    let hours = digits(hours, 2).filter(|h| *h < 24)?;
    let minutes = digits(minutes, 2).filter(|m| *m < 60 && minutes.len() == 2)?;
    Some((hours * 60 + minutes) * 60)
}

/// Seconds until the clock next shows `target`, both given as seconds after midnight.
pub fn seconds_until(target: u64, now: u64) -> u64 {
    match (target + DAY - now % DAY) % DAY {
        0 => DAY,
        wait => wait,
    }
}

/// How long until something starts, such as `in 3 h 12 min`.
pub fn describe_wait(start_at: u64, now: u64) -> String {
    let seconds = start_at.saturating_sub(now);
    if seconds == 0 {
        return "as soon as a download slot is free".to_string();
    }
    if seconds < 60 {
        return format!("in {seconds} s");
    }
    let minutes = seconds.div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("in {m} min"),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

/// The local time of day, as seconds after midnight.
#[cfg(windows)]
pub fn local_seconds_of_day() -> u64 {
    use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};
    // SAFETY: an all-zero SYSTEMTIME is valid, and GetLocalTime only writes to it.
    let time = unsafe {
        let mut time: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut time);
        time
    };
    (u64::from(time.wHour) * 60 + u64::from(time.wMinute)) * 60 + u64::from(time.wSecond)
}

/// UTC, because the standard library cannot tell the local time zone.
#[cfg(not(windows))]
pub fn local_seconds_of_day() -> u64 {
    crate::runner::unix_now() % DAY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_clock_times() {
        assert_eq!(parse_clock(" 02:30 "), Some(9000));
        assert_eq!(parse_clock("23:59"), Some(DAY - 60));
        for bad in ["", "24:00", "12:60", "12:5", "1230", "+1:30", "a:00", "001:00"] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
    }

    #[test]
    fn past_times_mean_tomorrow() {
        assert_eq!(seconds_until(9000, 8000), 1000);
        assert_eq!(seconds_until(8000, 9000), DAY - 1000);
        assert_eq!(seconds_until(9000, 9000), DAY);
    }

    #[test]
    fn describes_waiting_time() {
        assert_eq!(describe_wait(130, 100), "in 30 s");
        assert_eq!(describe_wait(3600 * 3 + 60 * 12, 0), "in 3 h 12 min");
        assert_eq!(describe_wait(7200, 0), "in 2 h");
        assert_eq!(describe_wait(5, 100), "as soon as a download slot is free");
    }
}
