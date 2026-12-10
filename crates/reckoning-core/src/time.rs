//! Dates and times as calendars write them.

use chrono::{DateTime, Duration, FixedOffset, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;

use crate::text::{Document, Line};

/// The zone a time is written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zone {
    /// Nine o'clock wherever you are.
    Floating,
    Utc,
    /// The name as written, and the zone it stands for.
    Named(String, Tz),
    Fixed(String, FixedOffset),
    /// A name nobody knows: shown as floating, written back as it was.
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stamp {
    Day(NaiveDate),
    At(NaiveDateTime, Zone),
}

impl Zone {
    pub fn named(tz: Tz) -> Zone {
        Zone::Named(tz.name().to_string(), tz)
    }

    /// The instant a wall clock shows `local`. A time the clocks skip is
    /// moved on by what they skip; of a time they show twice, the first.
    pub fn instant(&self, local: NaiveDateTime, here: Tz) -> DateTime<Utc> {
        match self {
            Zone::Utc => local.and_utc(),
            Zone::Fixed(_, offset) => (local - Duration::seconds(offset.local_minus_utc().into())).and_utc(),
            Zone::Named(_, tz) => from_wall(*tz, local),
            Zone::Floating | Zone::Unknown(_) => from_wall(here, local),
        }
    }

    pub fn wall(&self, at: DateTime<Utc>, here: Tz) -> NaiveDateTime {
        match self {
            Zone::Utc => at.naive_utc(),
            Zone::Fixed(_, offset) => at.with_timezone(offset).naive_local(),
            Zone::Named(_, tz) => at.with_timezone(tz).naive_local(),
            Zone::Floating | Zone::Unknown(_) => at.with_timezone(&here).naive_local(),
        }
    }
}

fn from_wall(tz: Tz, local: NaiveDateTime) -> DateTime<Utc> {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => at.to_utc(),
        LocalResult::None => {
            // The zone's offset just before the gap.
            let before = tz.from_utc_datetime(&(local - Duration::hours(24)));
            let offset = before.naive_local() - before.naive_utc();
            (local - offset).and_utc()
        }
    }
}

impl Stamp {
    pub fn is_day(&self) -> bool {
        matches!(self, Stamp::Day(_))
    }

    /// The date and time as written, midnight for a day.
    pub fn naive(&self) -> NaiveDateTime {
        match self {
            Stamp::Day(day) => day.and_time(NaiveTime::MIN),
            Stamp::At(at, _) => *at,
        }
    }

    /// This stamp's form (day, zone) at another time.
    pub fn at(&self, naive: NaiveDateTime) -> Stamp {
        match self {
            Stamp::Day(_) => Stamp::Day(naive.date()),
            Stamp::At(_, zone) => Stamp::At(naive, zone.clone()),
        }
    }

    pub fn instant(&self, here: Tz) -> DateTime<Utc> {
        match self {
            Stamp::Day(_) => Zone::Floating.instant(self.naive(), here),
            Stamp::At(at, zone) => zone.instant(*at, here),
        }
    }

    /// What a clock here shows. A day stays that day everywhere.
    pub fn here(&self, here: Tz) -> NaiveDateTime {
        match self {
            Stamp::At(at, zone) if !matches!(zone, Zone::Floating | Zone::Unknown(_)) => zone.instant(*at, here).with_timezone(&here).naive_local(),
            _ => self.naive(),
        }
    }

    /// What a clock in `like`'s zone shows.
    pub fn naive_like(&self, like: &Stamp, here: Tz) -> NaiveDateTime {
        match (self, like) {
            (Stamp::At(at, zone), Stamp::At(_, other)) if zone != other => other.wall(zone.instant(*at, here), here),
            _ => self.naive(),
        }
    }

    /// Whether both name the same occurrence. Programs differ in how they
    /// write one: another zone, or only its day.
    pub fn same(&self, other: &Stamp, here: Tz) -> bool {
        match (self, other) {
            (Stamp::At(..), Stamp::At(..)) => self.instant(here) == other.instant(here),
            _ => self.naive().date() == other.naive().date(),
        }
    }

    pub fn line(&self, name: &str) -> Line {
        match self {
            Stamp::Day(_) => Line::new(name, &[("VALUE", "DATE")], &self.value()),
            Stamp::At(_, Zone::Named(id, _) | Zone::Fixed(id, _) | Zone::Unknown(id)) => Line::new(name, &[("TZID", id)], &self.value()),
            Stamp::At(..) => Line::new(name, &[], &self.value()),
        }
    }

    pub fn value(&self) -> String {
        match self {
            Stamp::Day(day) => day.format("%Y%m%d").to_string(),
            Stamp::At(at, Zone::Utc) => at.format("%Y%m%dT%H%M%SZ").to_string(),
            Stamp::At(at, _) => at.format("%Y%m%dT%H%M%S").to_string(),
        }
    }
}

/// The zones a file names: its own definitions first, then the names
/// Windows, Outlook and others are known to use.
pub struct Zones(Option<calcard::icalendar::timezone::TzResolver<String>>);

impl Zones {
    pub fn of(doc: &Document) -> Zones {
        let named = doc.lines().iter().any(|l| l.param("TZID").is_some());
        Zones(named.then(|| calcard::icalendar::ICalendar::parse(doc.text()).ok().map(|c| c.build_owned_tz_resolver())).flatten())
    }

    pub fn get(&self, id: &str) -> Zone {
        use calcard::common::timezone::Tz as Known;
        // An IANA name is taken at its word, before a file's definition of it.
        if let Ok(tz) = id.trim_start_matches('/').parse::<Tz>() {
            return Zone::Named(id.into(), tz);
        }
        let found = self.0.as_ref().and_then(|z| z.resolve(id)).or_else(|| id.parse::<Known>().ok());
        match found {
            Some(Known::Tz(tz)) => Zone::Named(id.into(), tz),
            Some(Known::Fixed(offset)) => Zone::Fixed(id.into(), offset),
            _ => Zone::Unknown(id.into()),
        }
    }

    /// Every stamp on a line: EXDATE can carry several.
    pub fn stamps(&self, line: &Line) -> Vec<Stamp> {
        line.value.split(',').filter_map(|v| self.stamp(v, line)).collect()
    }

    pub fn first(&self, line: &Line) -> Option<Stamp> {
        self.stamp(line.value.split(',').next()?, line)
    }

    fn stamp(&self, value: &str, line: &Line) -> Option<Stamp> {
        // A period (RDATE) counts from its start.
        let value = value.trim().split('/').next()?;
        let day = digits(value.get(..8)?).and_then(|_| NaiveDate::parse_from_str(&value[..8], "%Y%m%d").ok())?;
        if value.len() == 8 {
            return Some(Stamp::Day(day));
        }
        let time = value.get(8..)?.strip_prefix(['T', 't'])?;
        let (time, utc) = match time.strip_suffix(['Z', 'z']) {
            Some(t) => (t, true),
            None => (time, false),
        };
        if time.len() != 6 {
            return None;
        }
        let n = digits(time)?;
        // A leap second has no place on a wall clock.
        let at = day.and_hms_opt(n / 10000, n / 100 % 100, (n % 100).min(59))?;
        let zone = match line.param("TZID") {
            _ if utc => Zone::Utc,
            Some(id) => self.get(id),
            None => Zone::Floating,
        };
        Some(Stamp::At(at, zone))
    }
}

fn digits(s: &str) -> Option<u32> {
    if s.bytes().all(|b| b.is_ascii_digit()) { s.parse().ok() } else { None }
}

/// A length such as `-P1DT2H`: whole days, and seconds besides.
pub fn length(value: &str) -> Option<(i64, i64)> {
    let value = value.trim();
    let (sign, rest) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.trim_start_matches('+')),
    };
    let rest = rest.strip_prefix(['P', 'p'])?;
    let (mut days, mut seconds, mut number) = (0i64, 0i64, String::new());
    let mut any = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            number.push(ch);
            continue;
        }
        if ch.eq_ignore_ascii_case(&'T') {
            continue;
        }
        let n: i64 = number.parse().ok().filter(|n| *n < 10_000_000)?;
        number.clear();
        any = true;
        match ch.to_ascii_uppercase() {
            'W' => days += n * 7,
            'D' => days += n,
            'H' => seconds += n * 3600,
            'M' => seconds += n * 60,
            'S' => seconds += n,
            _ => return None,
        }
    }
    (any && number.is_empty()).then_some((sign * days, sign * seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn clock_changes() {
        let ny = Tz::America__New_York;
        assert_eq!(from_wall(ny, at("2026-03-08 02:30")).naive_utc(), at("2026-03-08 07:30"));
        assert_eq!(from_wall(ny, at("2026-11-01 01:30")).naive_utc(), at("2026-11-01 05:30"));
        // Clocks that change at midnight.
        let cairo = Tz::Africa__Cairo;
        assert_eq!(from_wall(cairo, at("2026-04-24 00:15")).with_timezone(&cairo).naive_local(), at("2026-04-24 01:15"));
    }

    #[test]
    fn lengths() {
        assert_eq!(length("-PT15M"), Some((0, -900)));
        assert_eq!(length("P1W2DT3H"), Some((9, 10800)));
        assert_eq!(length("PT0S"), Some((0, 0)));
        for bad in ["", "P", "PT", "15M", "P5", "P999999999999W"] {
            assert_eq!(length(bad), None, "{bad}");
        }
    }

    #[test]
    fn names_other_programs_use() {
        let zones = Zones(None);
        assert!(matches!(zones.get("Eastern Standard Time"), Zone::Named(_, Tz::America__New_York)));
        assert!(matches!(zones.get("Nowhere at all"), Zone::Unknown(_)));
    }

    #[test]
    fn odd_dates_are_not_guessed_at() {
        let zones = Zones(None);
        for bad in ["", "2026", "20261341", "2006717T080000Z", "20261210T9", "20261210T250000", "2026121é"] {
            assert_eq!(zones.first(&Line::new("DTSTART", &[], bad)), None, "{bad}");
        }
    }
}
