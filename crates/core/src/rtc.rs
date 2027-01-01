use crate::clock;
use anyhow::Error;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use nix::{ioctl_none, ioctl_read, ioctl_write_ptr};
use std::fs::File;
use std::mem;
use std::os::unix::io::AsRawFd;
use std::path::Path;

ioctl_read!(rtc_read_alarm, b'p', 0x10, RtcWkalrm);
ioctl_write_ptr!(rtc_write_alarm, b'p', 0x0f, RtcWkalrm);
ioctl_none!(rtc_disable_alarm, b'p', 0x02);

#[repr(C)]
#[derive(Debug, Clone)]
pub struct RtcTime {
    tm_sec: libc::c_int,
    tm_min: libc::c_int,
    tm_hour: libc::c_int,
    tm_mday: libc::c_int,
    tm_mon: libc::c_int,
    tm_year: libc::c_int,
    tm_wday: libc::c_int,
    tm_yday: libc::c_int,
    tm_isdst: libc::c_int,
}

impl Default for RtcWkalrm {
    fn default() -> Self {
        unsafe { mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Debug, Clone)]
pub struct RtcWkalrm {
    enabled: libc::c_uchar,
    pending: libc::c_uchar,
    time: RtcTime,
}

impl RtcTime {
    fn year(&self) -> i32 {
        1900 + self.tm_year as i32
    }
}

impl RtcWkalrm {
    pub fn enabled(&self) -> bool {
        self.enabled == 1
    }

    pub fn year(&self) -> i32 {
        self.time.year()
    }
}

pub struct Rtc(File);

impl Rtc {
    pub fn new<P: AsRef<Path>>(path: P) -> Result<Rtc, Error> {
        let file = File::open(path)?;
        Ok(Rtc(file))
    }

    pub fn alarm(&self) -> Result<RtcWkalrm, Error> {
        let mut rwa = RtcWkalrm::default();
        unsafe {
            rtc_read_alarm(self.0.as_raw_fd(), &mut rwa)
                .map(|_| rwa)
                .map_err(|e| e.into())
        }
    }

    pub fn set_alarm(&self, days: f32) -> Result<i32, Error> {
        let rwa = RtcWkalrm {
            enabled: 1,
            pending: 0,
            time: alarm_time(clock::now().timestamp(), days)?,
        };
        unsafe { rtc_write_alarm(self.0.as_raw_fd(), &rwa).map_err(|e| e.into()) }
    }

    pub fn disable_alarm(&self) -> Result<i32, Error> {
        unsafe { rtc_disable_alarm(self.0.as_raw_fd()).map_err(|e| e.into()) }
    }
}

/// L'heure, en UTC comme l'horloge matérielle, `days` jours après `now`.
fn alarm_time(now: Timestamp, days: f32) -> Result<RtcTime, Error> {
    let delay = SignedDuration::from_secs((86_400.0 * days) as i64);
    let time = now.checked_add(delay)?.to_zoned_datetime(TimeZone::UTC);
    Ok(RtcTime {
        tm_sec: time.second() as libc::c_int,
        tm_min: time.minute() as libc::c_int,
        tm_hour: time.hour() as libc::c_int,
        tm_mday: time.day() as libc::c_int,
        tm_mon: time.month() as libc::c_int - 1,
        tm_year: time.year() as libc::c_int - 1900,
        tm_wday: -1,
        tm_yday: -1,
        tm_isdst: -1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alarm(now: &str, days: f32) -> [libc::c_int; 6] {
        let t = alarm_time(now.parse().unwrap(), days).unwrap();
        [
            t.tm_year, t.tm_mon, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec,
        ]
    }

    #[test]
    fn the_alarm_is_in_utc_whatever_the_daylight_saving() {
        // Passages à l'heure d'été et d'hiver en France.
        assert_eq!(alarm("2026-03-28T12:30:15Z", 1.0), [126, 2, 29, 12, 30, 15]);
        assert_eq!(
            alarm("2026-10-24T23:59:59.9Z", 0.5),
            [126, 9, 25, 11, 59, 59]
        );
        assert_eq!(alarm("1970-01-01T00:00:00Z", 3.0), [70, 0, 4, 0, 0, 0]);
    }

    #[test]
    fn an_absurd_delay_is_an_error() {
        for days in [1e9, f32::MAX, f32::INFINITY] {
            assert!(alarm_time(Timestamp::UNIX_EPOCH, days).is_err(), "{days}");
        }
    }
}
