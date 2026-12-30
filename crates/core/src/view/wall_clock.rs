use chrono::{DateTime, Local, TimeZone, Timelike};
use std::time::Duration;

/// How long to sleep so that a clock refresh lands just after the next minute change.
pub fn until_next_minute() -> Duration {
    until_next_minute_from(Local::now())
}

fn until_next_minute_from<Tz: TimeZone>(time: DateTime<Tz>) -> Duration {
    let into_minute = Duration::new(time.second() as u64, time.nanosecond().min(999_999_999));
    // A little past the boundary, so the label read on wake-up shows the new minute.
    Duration::from_secs(60) - into_minute + Duration::from_millis(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeps_until_just_after_the_next_minute() {
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap();
        assert_eq!(
            until_next_minute_from(at("2026-12-02T01:05:00+01:00")),
            Duration::from_millis(60_100)
        );
        assert_eq!(
            until_next_minute_from(at("2026-12-02T01:05:45.5+01:00")),
            Duration::from_millis(14_600)
        );
        assert_eq!(
            until_next_minute_from(at("2026-12-02T01:05:59.9+01:00")),
            Duration::from_millis(200)
        );
    }
}
