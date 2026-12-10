//! When events happen: repeats worked out, skipped and changed occurrences
//! applied.

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use chrono_tz::Tz;

use crate::event::{Event, Unread, events};
use crate::text::Document;
use crate::time::{Stamp, Zone};

/// One time an event happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub uid: String,
    /// Which occurrence of a repeating event this is; None for one that
    /// doesn't repeat.
    pub key: Option<Stamp>,
    pub start: Stamp,
    /// The moment it's over; for an all-day event, the day after its last.
    pub end: Stamp,
    /// On a clock here.
    pub from: NaiveDateTime,
    pub until: NaiveDateTime,
    /// The event it comes from, as a position in [`Document::parts`].
    pub part: usize,
    pub title: String,
    pub place: String,
    pub reminders: Vec<i64>,
}

/// The furthest back or forward a repeat is followed. Enough for a daily
/// event over 500 years; a repeat every second runs out first.
const STEPS: usize = 200_000;

/// What happens from `from` up to but not including `to`, by a clock in
/// `here`, earliest first.
pub fn between(doc: &Document, from: NaiveDate, to: NaiveDate, here: Tz) -> (Vec<Occurrence>, Vec<Unread>) {
    let (all, mut unread) = events(doc);
    let (found, odd) = among(&all, from, to, here);
    unread.extend(odd);
    (found, unread)
}

/// [`between`], for a file's events already read.
pub fn among(all: &[Event], from: NaiveDate, to: NaiveDate, here: Tz) -> (Vec<Occurrence>, Vec<Unread>) {
    let mut unread = Vec::new();
    let (from, to) = (from.and_time(NaiveTime::MIN), to.and_time(NaiveTime::MIN));
    let mut found = Vec::new();
    let mut add = |event: &Event, key: Option<Stamp>, start: Stamp, end: Stamp| {
        if event.cancelled {
            return;
        }
        let (a, b) = (start.here(here), end.here(here));
        if a < to && (b > from || a >= from) {
            found.push(Occurrence {
                uid: event.uid.clone(),
                key,
                start,
                end,
                from: a,
                until: b.max(a),
                part: event.part,
                title: event.title.clone(),
                place: event.place.clone(),
                reminders: event.reminders.clone(),
            });
        }
    };
    for event in all {
        if let Some(key) = &event.replaces {
            add(event, Some(key.clone()), event.start.clone(), event.end.clone());
            continue;
        }
        let repeats = event.repeat.is_some() || !event.extra.is_empty();
        if !repeats {
            add(event, None, event.start.clone(), event.end.clone());
            continue;
        }
        let changed: Vec<&Stamp> = all.iter().filter(|o| o.uid == event.uid).filter_map(|o| o.replaces.as_ref()).collect();
        // Two days on: zones are never further apart.
        let (starts, problem) = starts(event, to + Duration::days(2), here);
        if let Some(why) = problem {
            unread.push(Unread { title: event.title.clone(), why });
        }
        let long = event.end.naive_like(&event.start, here) - event.start.naive();
        let exact = event.end.instant(here) - event.start.instant(here);
        for start in starts {
            if changed.iter().chain(&event.skipped.iter().collect::<Vec<_>>()).any(|k| k.same(&start, here)) {
                continue;
            }
            // A day stays a day long and 9 to 5 stays 9 to 5 when the clocks
            // change; an event within the day keeps its length.
            let end = match &start {
                Stamp::At(_, zone) if exact < Duration::days(1) => start.at(zone.wall(start.instant(here) + exact, here)),
                _ => start.at(start.naive() + long),
            };
            add(event, Some(start.clone()), start, end);
        }
    }
    found.sort_by(|a, b| (a.from, !a.start.is_day(), &a.title).cmp(&(b.from, !b.start.is_day(), &b.title)));
    (found, unread)
}

/// Every start a repeating event's rule gives up to `stop`, skipped ones
/// included, in its own zone. Says why when the rule can't be followed; then
/// only what is certain is given.
pub(crate) fn starts(event: &Event, stop: NaiveDateTime, here: Tz) -> (Vec<Stamp>, Option<String>) {
    let first = event.start.naive();
    let mut out: Vec<NaiveDateTime> = vec![first];
    let mut problem = None;
    if let Some(rule) = &event.repeat {
        match follow(first, rule, &event.start, stop, here) {
            Ok((dates, ended)) => {
                out.extend(dates);
                if !ended {
                    problem = Some("it repeats too often to show".into());
                }
            }
            Err(why) => problem = Some(why),
        }
    }
    out.extend(event.extra.iter().map(|s| s.naive_like(&event.start, here)).filter(|d| *d <= stop));
    out.sort();
    out.dedup();
    (out.into_iter().map(|d| event.start.at(d)).collect(), problem)
}

/// The rule followed on a wall clock with no zone, so that nine o'clock
/// stays nine o'clock; the zone is applied to the results.
fn follow(first: NaiveDateTime, rule: &str, form: &Stamp, stop: NaiveDateTime, here: Tz) -> Result<(Vec<NaiveDateTime>, bool), String> {
    let rule = Rule::read(rule);
    let odd = |key: &str, plain: &str| rule.get(key).is_some_and(|v| !v.eq_ignore_ascii_case(plain));
    if odd("RSCALE", "GREGORIAN") || odd("SKIP", "OMIT") {
        return Err("it repeats by a calendar Reckoning doesn't know".into());
    }
    if rule.get("INTERVAL").is_some_and(|n| n.parse::<u16>().is_ok_and(|n| n == 0)) {
        return Err("how it repeats can't be read".into());
    }
    let mut plain = rule.clone();
    plain.remove("RSCALE");
    plain.remove("SKIP");
    if let Some(until) = rule.until(form, here) {
        plain.set("UNTIL", &until.format("%Y%m%dT%H%M%SZ").to_string());
    } else if rule.get("UNTIL").is_some() {
        return Err("the day it stops repeating can't be read".into());
    }
    let text = format!("DTSTART:{}\nRRULE:{}", first.format("%Y%m%dT%H%M%SZ"), plain.text());
    let set: rrule::RRuleSet = text.parse().map_err(|_| "how it repeats can't be read".to_string())?;
    let set = set.limit();
    let mut out = Vec::new();
    for (step, date) in (&set).into_iter().enumerate() {
        let date: NaiveDateTime = date.naive_utc();
        if date > stop {
            break;
        }
        if step >= STEPS {
            return Ok((out, false));
        }
        out.push(date);
    }
    Ok((out, true))
}

/// FREQ=WEEKLY;COUNT=4, its parts in the order they were written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule(Vec<(String, String)>);

impl Rule {
    pub fn read(text: &str) -> Rule {
        Rule(
            text.split(';')
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.split_whitespace().collect::<String>()))
                .collect(),
        )
    }

    pub fn text(&self) -> String {
        self.0.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";")
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value.into(),
            None => self.0.push((key.into(), value.into())),
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.0.retain(|(k, _)| k != key);
    }

    pub fn has_days(&self) -> bool {
        self.0.iter().any(|(k, _)| k.starts_with("BY") && !matches!(k.as_str(), "BYHOUR" | "BYMINUTE" | "BYSECOND"))
    }

    /// The last moment it may happen, on the event's own clock.
    pub fn until(&self, form: &Stamp, here: Tz) -> Option<NaiveDateTime> {
        let value = self.get("UNTIL")?;
        let utc = value.ends_with(['Z', 'z']);
        let value = value.trim_end_matches(['Z', 'z']);
        if value.len() == 8 {
            return NaiveDate::parse_from_str(value, "%Y%m%d").ok()?.and_hms_opt(23, 59, 59);
        }
        let at = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok()?;
        match form {
            // A day's UNTIL is a day, whatever time is tacked on.
            Stamp::Day(_) => at.date().and_hms_opt(23, 59, 59),
            Stamp::At(_, zone) if utc => Some(zone.wall(at.and_utc(), here)),
            Stamp::At(..) => Some(at),
        }
    }

    pub fn set_until(&mut self, last: NaiveDateTime, form: &Stamp, here: Tz) {
        self.remove("COUNT");
        let value = match form {
            Stamp::Day(_) => last.format("%Y%m%d").to_string(),
            Stamp::At(_, Zone::Floating) => last.format("%Y%m%dT%H%M%S").to_string(),
            Stamp::At(_, zone) => {
                let at: DateTime<Utc> = zone.instant(last, here);
                at.format("%Y%m%dT%H%M%SZ").to_string()
            }
        };
        self.set("UNTIL", &value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Tz = Tz::America__New_York;

    fn file(body: &str) -> Document {
        let events: String = body.split("--").map(|e| format!("BEGIN:VEVENT\nUID:a\n{}\nEND:VEVENT\n", e.trim())).collect();
        Document::parse(&format!("BEGIN:VCALENDAR\n{events}END:VCALENDAR\n")).unwrap()
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn list(body: &str, from: &str, to: &str) -> Vec<String> {
        let (found, unread) = between(&file(body), day(from), day(to), HERE);
        assert_eq!(unread, []);
        found.iter().map(|o| o.from.format("%m-%d %H:%M").to_string()).collect()
    }

    #[test]
    fn nine_stays_nine_when_the_clocks_change() {
        let body = "DTSTART;TZID=America/New_York:20260306T090000\nRRULE:FREQ=DAILY";
        assert_eq!(list(body, "2026-03-07", "2026-03-10"), ["03-07 09:00", "03-08 09:00", "03-09 09:00"]);
        // Berlin changes three weeks later, so it moves by an hour here.
        let body = "DTSTART;TZID=Europe/Berlin:20260306T150000\nRRULE:FREQ=DAILY";
        assert_eq!(list(body, "2026-03-07", "2026-03-10"), ["03-07 09:00", "03-08 10:00", "03-09 10:00"]);
    }

    #[test]
    fn times_the_clocks_skip_or_repeat() {
        let body = "DTSTART;TZID=America/New_York:20260307T023000\nRRULE:FREQ=DAILY;COUNT=3";
        assert_eq!(list(body, "2026-03-07", "2026-03-11"), ["03-07 02:30", "03-08 03:30", "03-09 02:30"]);
        let body = "DTSTART;TZID=America/New_York:20261031T013000\nRRULE:FREQ=DAILY;COUNT=3";
        assert_eq!(list(body, "2026-10-31", "2026-11-04"), ["10-31 01:30", "11-01 01:30", "11-02 01:30"]);
    }

    #[test]
    fn a_series_stops_on_the_right_day() {
        for (zone, start, until, last) in [
            ("America/New_York", "20260306T210000", "20260310T000000Z", "20260308T210000"),
            ("America/New_York", "20260306T210000", "20260310T010000Z", "20260309T210000"),
            ("Asia/Tokyo", "20260306T080000", "20260309T230000Z", "20260310T080000"),
            ("Australia/Sydney", "20260306T090000", "20260309T220000Z", "20260310T090000"),
        ] {
            let doc = file(&format!("DTSTART;TZID={zone}:{start}\nRRULE:FREQ=DAILY;UNTIL={until}"));
            let (found, _) = between(&doc, day("2026-03-01"), day("2026-04-01"), HERE);
            assert_eq!(found.last().unwrap().start.value(), last, "{zone} {until}");
        }
    }

    #[test]
    fn skipped_and_changed_occurrences() {
        let body = "DTSTART;TZID=America/New_York:20260306T090000\nRRULE:FREQ=DAILY;COUNT=5\nEXDATE:20260307T140000Z\n\
                    --RECURRENCE-ID;TZID=America/New_York:20260309T090000\nDTSTART;TZID=America/New_York:20260320T120000\n\
                    --RECURRENCE-ID;TZID=America/New_York:20260310T090000\nSTATUS:CANCELLED\nDTSTART;TZID=America/New_York:20260310T090000";
        assert_eq!(list(body, "2026-03-01", "2026-04-01"), ["03-06 09:00", "03-08 09:00", "03-20 12:00"]);
        // Only what falls in the days asked for.
        assert_eq!(list(body, "2026-03-09", "2026-03-10"), [""; 0]);
    }

    #[test]
    fn all_day_events_keep_their_day_everywhere() {
        let doc = file("DTSTART;VALUE=DATE:20261225\nRRULE:FREQ=YEARLY");
        for here in [Tz::Pacific__Kiritimati, Tz::America__Los_Angeles, Tz::UTC] {
            let (found, _) = between(&doc, day("2027-12-25"), day("2027-12-26"), here);
            assert_eq!(found.len(), 1, "{here}");
            assert!(between(&doc, day("2027-12-26"), day("2027-12-27"), here).0.is_empty());
        }
    }

    #[test]
    fn events_already_under_way_are_included() {
        let body = "DTSTART;VALUE=DATE:20261223\nDTEND;VALUE=DATE:20261228";
        assert_eq!(list(body, "2026-12-27", "2026-12-28"), ["12-23 00:00"]);
        assert_eq!(list(body, "2026-12-28", "2026-12-29"), [""; 0]);
        let body = "DTSTART;TZID=America/New_York:20261210T220000\nDTEND;TZID=America/New_York:20261211T020000\nRRULE:FREQ=DAILY;COUNT=1";
        assert_eq!(list(body, "2026-12-11", "2026-12-12"), ["12-10 22:00"]);
    }

    #[test]
    fn a_day_is_a_day_long_when_the_clocks_change() {
        let doc = file("DTSTART;VALUE=DATE:20260301\nDURATION:P1D\nRRULE:FREQ=DAILY");
        assert_eq!(between(&doc, day("2026-03-08"), day("2026-03-09"), HERE).0.len(), 1);
    }

    #[test]
    fn repeats_that_cant_be_followed_say_so() {
        for rule in ["FREQ=SOMETIMES", "FREQ=DAILY;INTERVAL=0", "RSCALE=HEBREW;FREQ=YEARLY", "FREQ=DAILY;UNTIL=soon", "FREQ=SECONDLY", ""] {
            let doc = file(&format!("SUMMARY:Odd\nDTSTART:19700101T090000\nRRULE:{rule}"));
            let begun = std::time::Instant::now();
            let (_, unread) = between(&doc, day("2026-01-01"), day("2026-02-01"), HERE);
            assert_eq!(unread.len(), 1, "{rule}");
            assert!(begun.elapsed().as_secs() < 5, "{rule} took {:?}", begun.elapsed());
        }
        // Never happens again, and doesn't hang finding out.
        let doc = file("DTSTART:20260201T090000\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30");
        assert_eq!(between(&doc, day("2026-01-01"), day("2027-01-01"), HERE).0.len(), 1);
    }

    #[test]
    fn a_century_of_daily_events_still_shows_this_month() {
        let body = "DTSTART:19260101T090000\nRRULE:FREQ=DAILY";
        assert_eq!(list(body, "2026-12-01", "2027-01-01").len(), 31);
    }
}
