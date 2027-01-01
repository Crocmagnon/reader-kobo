//! L'heure de la liseuse, dans son fuseau.

use jiff::tz::TimeZone;
use jiff::{civil, Timestamp, ZonedDateTime};
use std::fmt::Write;
use std::time::SystemTime;

/// Le fuseau de `TZ`, sinon celui de `/etc/localtime`, sinon UTC.
pub fn time_zone() -> TimeZone {
    TimeZone::try_system()
        // Un `TZ` illisible laisse jiff en UTC : revenir à `/etc/localtime`.
        .or_else(|_| TimeZone::try_system_with_tz_env(None))
        .unwrap_or(TimeZone::UTC)
}

pub fn now() -> ZonedDateTime {
    at(SystemTime::now())
}

/// La date et l'heure sans fuseau, telles qu'elles sont enregistrées.
pub fn local_now() -> civil::DateTime {
    now().datetime()
}

// `ZonedDateTime::now` panique sur une horloge hors des bornes de jiff.
fn at(time: SystemTime) -> ZonedDateTime {
    Timestamp::try_from(time)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(time_zone())
}

/// `time` en RFC 3339, avec 0, 3, 6 ou 9 décimales : la forme déjà écrite dans l'état de synchro.
pub fn rfc3339(time: &ZonedDateTime) -> String {
    let fraction = match time.subsec_nanosecond() {
        0 => "",
        n if n % 1_000_000 == 0 => "%.3f",
        n if n % 1_000 == 0 => "%.6f",
        _ => "%.9f",
    };
    time.strftime(&format!("%Y-%m-%dT%H:%M:%S{fraction}%:z"))
        .to_string()
}

/// `time` selon un format saisi dans `Settings.toml`. Une directive inconnue reste telle quelle.
pub fn format(time: &ZonedDateTime, format: &str) -> String {
    let mut text = String::new();
    if write!(text, "{}", time.strftime(&with_former_meaning(format))).is_err() {
        return format.to_string();
    }
    text
}

/// Remplace les directives que jiff écrit autrement que chrono, employé jusqu'ici.
fn with_former_meaning(format: &str) -> String {
    let mut out = String::with_capacity(format.len());
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('c') => out.push_str("%a %b %e %H:%M:%S %Y"),
            Some('x') => out.push_str("%m/%d/%y"),
            Some('r') => out.push_str("%I:%M:%S %p"),
            Some('v') => out.push_str("%e-%b-%Y"),
            Some('+') => out.push_str("%Y-%m-%dT%H:%M:%S%.f%:z"),
            Some('Z') => out.push_str("%:z"),
            Some('f') => out.push_str("%9f"),
            Some(other) => out.extend(['%', other]),
            None => out.push('%'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::Duration;

    const CHILD: &str = "PLATO_TEST_TIME_ZONE";

    /// Les décalages d'hiver et d'été de 2026 du fuseau vu par un processus lancé avec ce `TZ`.
    fn offsets(tz: Option<&str>) -> String {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["clock::tests::print_the_offsets", "--exact", "--nocapture"])
            .env(CHILD, "1");
        match tz {
            Some(tz) => command.env("TZ", tz),
            None => command.env_remove("TZ"),
        };
        let output = command.output().unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout
            .split_once("offsets ")
            .and_then(|(_, rest)| rest.lines().next())
            .unwrap_or_else(|| panic!("no offsets for {tz:?}: {stdout}"))
            .to_string()
    }

    #[test]
    fn print_the_offsets() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let zone = time_zone();
        let offset = |date: &str| {
            let time: Timestamp = date.parse().unwrap();
            zone.to_offset(time).seconds() / 3600
        };
        println!(
            "offsets {} {}",
            offset("2026-01-15T12:00:00Z"),
            offset("2026-07-15T12:00:00Z")
        );
    }

    #[test]
    fn tz_names_and_rules_are_followed() {
        for (tz, expected) in [
            ("Europe/Paris", "1 2"),
            (":Europe/Paris", "1 2"),
            ("/usr/share/zoneinfo/Europe/Paris", "1 2"),
            ("CET-1CEST,M3.5.0,M10.5.0/3", "1 2"),
            ("Asia/Tokyo", "9 9"),
            ("JST-9", "9 9"),
            ("", "0 0"),
        ] {
            assert_eq!(offsets(Some(tz)), expected, "TZ={tz}");
        }
    }

    // Ne distingue rien sur une machine en UTC, comme celles de la CI.
    #[test]
    fn an_unreadable_tz_counts_as_none() {
        let unset = offsets(None);
        for tz in ["Bad/Zone", "CET-1CEST", "localtime", "n'importe quoi"] {
            assert_eq!(offsets(Some(tz)), unset, "TZ={tz}");
        }
    }

    #[test]
    fn a_deranged_clock_does_not_panic() {
        assert_eq!(
            at(SystemTime::UNIX_EPOCH).timestamp(),
            Timestamp::UNIX_EPOCH
        );
        let before = SystemTime::UNIX_EPOCH - Duration::from_secs(3_000_000_000);
        assert_eq!(at(before).timestamp().as_second(), -3_000_000_000);
        // Après l'an 9999.
        let far = SystemTime::UNIX_EPOCH + Duration::from_secs(1 << 40);
        assert_eq!(at(far).timestamp(), Timestamp::UNIX_EPOCH);
    }

    #[test]
    fn rfc3339_is_written_as_before() {
        // Écrites par `to_rfc3339` de chrono.
        for written in [
            "2026-11-29T10:00:00+01:00",
            "2026-11-29T10:00:00.026+01:00",
            "2026-11-29T10:00:00.026490+01:00",
            "2026-11-29T10:00:00.123456789+01:00",
            "2026-03-29T03:00:00.500+02:00",
            "1970-01-01T00:00:00+00:00",
        ] {
            let offset = written[written.len() - 6..written.len() - 3]
                .parse()
                .unwrap();
            let zone = TimeZone::fixed(jiff::tz::offset(offset));
            let time = written.parse::<Timestamp>().unwrap();
            assert_eq!(rfc3339(&time.to_zoned_datetime(zone)), written);
        }
    }

    fn summer_morning() -> ZonedDateTime {
        civil::date(2026, 8, 2)
            .at(9, 5, 7, 26_000_000)
            .to_zoned_datetime(TimeZone::fixed(jiff::tz::offset(2)))
            .unwrap()
    }

    #[test]
    fn user_formats_are_written_as_before() {
        let time = summer_morning();
        // Les valeurs attendues sont celles de chrono.
        for (directive, expected) in [
            ("%H:%M", "09:05"),
            ("%-H h %M", "9 h 05"),
            ("%l:%M %p", " 9:05 AM"),
            ("%A %-d %B %Y", "Sunday 2 August 2026"),
            ("%a %e %b %y, %j", "Sun  2 Aug 26, 214"),
            ("%c", "Sun Aug  2 09:05:07 2026"),
            ("%x %X", "08/02/26 09:05:07"),
            ("%r", "09:05:07 AM"),
            ("%v", " 2-Aug-2026"),
            ("%+", "2026-08-02T09:05:07.026+02:00"),
            ("%Z %z %:z", "+02:00 +0200 +02:00"),
            ("%f %.3f", "026000000 .026"),
            ("%%c %%Z", "%c %Z"),
        ] {
            assert_eq!(format(&time, directive), expected, "{directive}");
        }
    }

    #[test]
    fn an_invalid_format_does_not_panic() {
        let time = summer_morning();
        for invalid in ["%", "a %", "%-", "%:", "%!", "%é", "%99999999999d", "%.99f"] {
            format(&time, invalid);
        }
        assert_eq!(format(&time, "%H %! %M"), "09 %! 05");
    }
}
