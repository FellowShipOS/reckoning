//! The time zone, the clock's 12 or 24 hours and the day weeks start on, as
//! this computer is set.

use chrono::{NaiveDateTime, NaiveTime, Timelike, Utc, Weekday};
use chrono_tz::Tz;

/// The zone this computer is in, read afresh: it can change on a journey.
pub fn zone() -> Tz {
    let named = |name: &str| name.parse::<Tz>().ok();
    std::env::var("TZ")
        .ok()
        .and_then(|z| named(z.trim_start_matches(':')))
        .or_else(|| {
            let link = std::fs::read_link("/etc/localtime").ok()?;
            let path = link.to_str()?;
            named(path.split_once("zoneinfo/")?.1)
        })
        .or_else(|| named(std::fs::read_to_string("/etc/timezone").ok()?.trim()))
        .unwrap_or(Tz::UTC)
}

pub fn now() -> NaiveDateTime {
    Utc::now().with_timezone(&zone()).naive_local()
}

/// Whether Settings, Date and time says 24-hour.
pub fn is_24_hour() -> bool {
    let Some(home) = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".config")))
    else {
        return false;
    };
    std::fs::read_to_string(home.join("fellowship/clock")).is_ok_and(|text| {
        text.lines().any(|l| l.split_once('=').is_some_and(|(k, v)| k.trim() == "format" && v.trim() == "24-hour"))
    })
}

/// "2 PM", "2:30 PM" or "14:30".
pub fn time(at: NaiveTime, full: bool) -> String {
    if full {
        return at.format("%H:%M").to_string();
    }
    let (pm, hour) = at.hour12();
    let half = if pm { "PM" } else { "AM" };
    if at.minute() == 0 { format!("{hour} {half}") } else { format!("{hour}:{:02} {half}", at.minute()) }
}

/// The day weeks start on where this computer's regional format is from.
pub fn week_start() -> Weekday {
    let set = ["LC_ALL", "LC_TIME", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default();
    week_start_of(&set)
}

fn week_start_of(locale: &str) -> Weekday {
    const SUNDAY: &str = "US CA MX BR AR CL CO PE VE GT HN NI PA PR SV DO JP KR TW HK MO PH TH IL IN PK BD NP SG ID ZA KE ZW SA YE";
    const SATURDAY: &str = "AE BH DZ EG IQ IR JO KW LY OM QA SD SY AF";
    let place = locale.split(['.', '@']).next().and_then(|l| l.split_once('_')).map_or("", |(_, p)| p);
    let among = |list: &str| !place.is_empty() && list.split(' ').any(|p| p == place);
    if among(SUNDAY) {
        Weekday::Sun
    } else if among(SATURDAY) {
        Weekday::Sat
    } else {
        Weekday::Mon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        let at = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        assert_eq!([time(at(0, 0), false), time(at(12, 5), false), time(at(14, 30), false), time(at(9, 0), true)], ["12 AM", "12:05 PM", "2:30 PM", "09:00"]);
    }

    #[test]
    fn weeks() {
        assert_eq!(["en_US.UTF-8", "en_GB.UTF-8", "ar_EG", "C", ""].map(week_start_of), [Weekday::Sun, Weekday::Mon, Weekday::Sat, Weekday::Mon, Weekday::Mon]);
    }
}
