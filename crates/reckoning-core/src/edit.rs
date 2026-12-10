//! Making, changing and deleting events.
//!
//! Every function returns a new [`Document`] and leaves the one it was given
//! alone, so a failed edit changes nothing.

use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use chrono_tz::Tz;

use crate::event::{Event, events, reminders};
use crate::repeat::{Occurrence, Rule, starts};
use crate::text::{Document, Line, escape};
use crate::time::{Stamp, Zone, Zones};
use crate::{Error, Result};

/// An event as the editor shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub title: String,
    pub place: String,
    pub notes: String,
    pub start: Stamp,
    pub end: Stamp,
    /// An iCalendar rule, such as FREQ=WEEKLY.
    pub repeat: Option<String>,
    /// Minutes before the start.
    pub reminders: Vec<i64>,
}

/// Which of a repeating event's occurrences an edit is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    This,
    Later,
    All,
}

/// What an edit comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The file as it should now be; None when it should go.
    pub doc: Option<Document>,
    /// A second file: the later half of a series that was split.
    pub added: Option<(String, Document)>,
}

impl Change {
    fn to(doc: Document) -> Change {
        Change { doc: Some(doc), added: None }
    }
}

/// What the moment of an edit supplies.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub at: DateTime<Utc>,
    pub here: Tz,
}

impl Now {
    fn line(&self, name: &str) -> Line {
        Line::new(name, &[], &self.at.format("%Y%m%dT%H%M%SZ").to_string())
    }
}

pub fn new_uid() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Draft {
    /// The editor's contents for an occurrence.
    pub fn of(doc: &Document, occurrence: &Occurrence) -> Result<Draft> {
        let event = find(doc, |e| e.part == occurrence.part)?;
        let repeat = owner(doc, occurrence).ok().and_then(|m| m.repeat);
        Ok(Draft {
            title: event.title,
            place: event.place,
            notes: event.notes,
            start: occurrence.start.clone(),
            end: occurrence.end.clone(),
            repeat,
            reminders: event.reminders,
        })
    }

    fn check(&self, here: Tz) -> Result<()> {
        let ok = match (&self.start, &self.end) {
            (Stamp::Day(a), Stamp::Day(b)) => b > a,
            (Stamp::At(..), Stamp::At(..)) => self.end.instant(here) >= self.start.instant(here),
            _ => false,
        };
        if !ok {
            return Err(Error::EndBeforeStart);
        }
        // Nothing may break out of its line, or leave a rule no one can read.
        if let Some(rule) = &self.repeat
            && (rule.contains(['\r', '\n', ':']) || Rule::read(rule).get("FREQ").is_none())
        {
            return Err(Error::Repeat(rule.clone()));
        }
        Ok(())
    }
}

/// A file holding one new event.
pub fn create(uid: &str, draft: &Draft, now: Now) -> Result<Document> {
    draft.check(now.here)?;
    let text = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//FellowshipOS//Reckoning//EN\r\nBEGIN:VEVENT\r\nUID:{}\r\nDTSTAMP:19700101T000000Z\r\nDTSTART:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        escape(uid),
        draft.start.value(),
    );
    let mut doc = Document::parse(&text)?;
    let part = doc.find("VEVENT")[0];
    doc.set(part, draft.start.line("DTSTART"));
    doc.set(part, draft.end.line("DTEND"));
    write(&mut doc, part, None, draft, now);
    if let Some(rule) = &draft.repeat {
        doc.set(part, Line::new("RRULE", &[], rule));
    }
    define_zones(&mut doc);
    Ok(doc)
}

/// Save what the editor holds for `occurrence`.
pub fn change(doc: &Document, occurrence: &Occurrence, draft: &Draft, scope: Scope, now: Now) -> Result<Change> {
    draft.check(now.here)?;
    let Some(key) = &occurrence.key else {
        return change_all(doc, occurrence, draft, now).map(Change::to);
    };
    only_one(doc, &occurrence.uid)?;
    match scope {
        Scope::All => change_all(doc, occurrence, draft, now).map(Change::to),
        Scope::This => change_this(doc, occurrence, key, draft, now).map(Change::to),
        Scope::Later if is_first(doc, &occurrence.uid, key, now.here)? => change_all(doc, occurrence, draft, now).map(Change::to),
        Scope::Later => {
            let uid = new_uid();
            let rest = rest_of(doc, &occurrence.uid, key, &uid, now)?;
            // The same occurrence, in the file of its own.
            let same = Occurrence { uid: uid.clone(), part: part_for(&rest, &uid, key, now.here)?, ..occurrence.clone() };
            // Left as it was, the rule counts on from the split.
            let kept = draft.repeat == master(doc, &occurrence.uid)?.repeat;
            let draft = if kept { Draft { repeat: master(&rest, &uid)?.repeat, ..draft.clone() } } else { draft.clone() };
            let rest = change_all(&rest, &same, &draft, now)?;
            Ok(Change { doc: Some(stop_before(doc, &occurrence.uid, key, now)?), added: Some((uid, rest)) })
        }
    }
}

pub fn delete(doc: &Document, occurrence: &Occurrence, scope: Scope, now: Now) -> Result<Change> {
    let uid = &occurrence.uid;
    let whole = |doc: &Document| -> Result<Change> {
        let mut doc = doc.clone();
        while let Some(event) = events(&doc).0.into_iter().find(|e| e.uid == *uid) {
            doc.remove_part(event.part);
        }
        let empty = !["VEVENT", "VTODO", "VJOURNAL"].iter().any(|n| !doc.find(n).is_empty());
        Ok(Change { doc: (!empty).then_some(doc), added: None })
    };
    if occurrence.key.is_none() {
        let mut doc = doc.clone();
        doc.remove_part(find(&doc, |e| e.part == occurrence.part)?.part);
        let empty = !["VEVENT", "VTODO", "VJOURNAL"].iter().any(|n| !doc.find(n).is_empty());
        return Ok(Change { doc: (!empty).then_some(doc), added: None });
    }
    only_one(doc, uid)?;
    match (&occurrence.key, scope) {
        (None, _) | (_, Scope::All) => whole(doc),
        (Some(key), Scope::Later) => {
            if is_first(doc, uid, key, now.here)? {
                return whole(doc);
            }
            stop_before(doc, uid, key, now).map(Change::to)
        }
        (Some(key), Scope::This) => {
            let mut doc = doc.clone();
            if let Some(changed) = events(&doc).0.into_iter().find(|e| e.uid == *uid && e.replaces.as_ref().is_some_and(|k| k.same(key, now.here))) {
                doc.remove_part(changed.part);
            }
            let Ok(event) = master(&doc, uid) else {
                // Only this one occurrence was in the file.
                return if events(&doc).0.is_empty() { Ok(Change { doc: None, added: None }) } else { Ok(Change::to(doc)) };
            };
            let skip = event.start.at(key.naive_like(&event.start, now.here));
            doc.add(event.part, skip.line("EXDATE"));
            stamp(&mut doc, event.part, now);
            Ok(Change::to(doc))
        }
    }
}

fn find(doc: &Document, test: impl Fn(&Event) -> bool) -> Result<Event> {
    events(doc).0.into_iter().find(test).ok_or(Error::Missing)
}

/// The event an occurrence belongs to. Files exist in which several events
/// share one id, or have none, so its place comes first.
fn owner(doc: &Document, occurrence: &Occurrence) -> Result<Event> {
    find(doc, |e| e.part == occurrence.part && e.replaces.is_none()).or_else(|_| master(doc, &occurrence.uid))
}

/// Editing one series among several with the same id could change the wrong
/// one.
fn only_one(doc: &Document, uid: &str) -> Result<()> {
    match events(doc).0.iter().filter(|e| e.uid == uid && e.replaces.is_none()).count() {
        0 | 1 => Ok(()),
        _ => Err(Error::SharedId),
    }
}

fn master(doc: &Document, uid: &str) -> Result<Event> {
    find(doc, |e| e.uid == uid && e.replaces.is_none())
}

/// The changed occurrence `key`, or the event it comes from.
fn part_for(doc: &Document, uid: &str, key: &Stamp, here: Tz) -> Result<usize> {
    find(doc, |e| e.uid == uid && e.replaces.as_ref().is_some_and(|k| k.same(key, here))).or_else(|_| master(doc, uid)).map(|e| e.part)
}

fn is_first(doc: &Document, uid: &str, key: &Stamp, here: Tz) -> Result<bool> {
    let event = master(doc, uid)?;
    Ok(key.naive_like(&event.start, here) <= event.start.naive())
}

fn change_this(doc: &Document, occurrence: &Occurrence, key: &Stamp, draft: &Draft, now: Now) -> Result<Document> {
    let mut doc = doc.clone();
    let uid = &occurrence.uid;
    let already = events(&doc).0.into_iter().find(|e| e.uid == *uid && e.replaces.as_ref().is_some_and(|k| k.same(key, now.here)));
    let part = match already {
        Some(event) => event.part,
        None => {
            // A copy of the event, for this occurrence only.
            let event = owner(&doc, occurrence)?;
            let copy = doc.slice(event.part);
            doc.insert(doc.parts()[event.part].end + 1, copy);
            let part = (0..doc.parts().len())
                .find(|&p| doc.parts()[p].name == "VEVENT" && doc.parts()[p].begin > doc.parts()[event.part].end)
                .ok_or(Error::Missing)?;
            for name in ["RRULE", "RDATE", "EXDATE", "EXRULE", "DURATION"] {
                doc.remove(part, name);
            }
            doc.add(part, event.start.at(key.naive_like(&event.start, now.here)).line("RECURRENCE-ID"));
            doc.set(part, occurrence.start.line("DTSTART"));
            doc.set(part, occurrence.end.line("DTEND"));
            part
        }
    };
    let event = find(&doc, |e| e.part == part)?;
    write(&mut doc, part, Some(&event), draft, now);
    define_zones(&mut doc);
    Ok(doc)
}

/// Change an event that doesn't repeat, or every occurrence of one that
/// does. The editor showed one occurrence; however far that one was moved,
/// all of them move.
fn change_all(doc: &Document, occurrence: &Occurrence, draft: &Draft, now: Now) -> Result<Document> {
    let here = now.here;
    let mut doc = doc.clone();
    let uid = &occurrence.uid;
    let Ok(event) = owner(&doc, occurrence) else {
        // A lone changed occurrence whose event isn't in the file.
        let event = find(&doc, |e| e.part == occurrence.part)?;
        write(&mut doc, event.part, Some(&event), draft, now);
        return Ok(doc);
    };
    // The occurrence in the editor may be one that was changed before. Only
    // what was changed in the editor this time goes to the others.
    let shown = Draft::of(&doc, occurrence)?;
    let apply = |to: &Event, whole: bool| {
        fn pick<T: Clone + PartialEq>(shown: &T, new: &T, old: &T, master: &T, whole: bool) -> T {
            if shown != new && (whole || old == master) { new.clone() } else { old.clone() }
        }
        Draft {
            title: pick(&shown.title, &draft.title, &to.title, &event.title, whole),
            place: pick(&shown.place, &draft.place, &to.place, &event.place, whole),
            notes: pick(&shown.notes, &draft.notes, &to.notes, &event.notes, whole),
            reminders: pick(&shown.reminders, &draft.reminders, &to.reminders, &event.reminders, whole),
            start: to.start.clone(),
            end: to.end.clone(),
            repeat: None,
        }
    };
    let by = draft.start.naive() - occurrence.start.naive();
    let days = (draft.start.naive().date() - occurrence.start.naive().date()).num_days();
    let moved = occurrence.start != draft.start;
    let new_rule = draft.repeat != event.repeat;
    let form = if moved { draft.start.clone() } else { event.start.clone() };

    let shift = |s: &Stamp| -> Stamp { form.at(s.naive_like(&event.start, here) + by) };
    let start = if occurrence.key.is_none() { draft.start.clone() } else { shift(&event.start) };
    let length = |start: &Stamp, end: &Stamp| end.naive_like(start, here) - start.naive();
    let mut long = length(&draft.start, &draft.end);
    if long == length(&occurrence.start, &occurrence.end) && draft.start.is_day() == event.start.is_day() {
        long = length(&event.start, &event.end);
    }
    let end = if occurrence.key.is_none() {
        draft.end.clone()
    } else if !moved && draft.end == occurrence.end {
        // Untouched, so as written: perhaps in another zone.
        event.end.clone()
    } else {
        start.at(start.naive() + long)
    };

    let mut repeat = draft.repeat.clone();
    if moved && !new_rule && let Some(rule) = &event.repeat {
        repeat = Some(move_rule(rule, &event.start, &form, by, days, here)?);
    }
    let whole = Draft { start, end, ..apply(&event, true) };

    if moved && occurrence.key.is_some() {
        // Skipped and changed occurrences are known by their start, so they
        // move too.
        let skipped: Vec<Stamp> = event.skipped.iter().map(shift).collect();
        let extra: Vec<Stamp> = event.extra.iter().map(shift).collect();
        for (name, stamps) in [("EXDATE", skipped), ("RDATE", extra)] {
            doc.remove(event.part, name);
            for s in stamps {
                doc.add(event.part, s.line(name));
            }
        }
        for changed in events(&doc).0.into_iter().filter(|e| e.uid == *uid) {
            if let Some(key) = &changed.replaces {
                doc.set(changed.part, shift(key).line("RECURRENCE-ID"));
            }
        }
    }
    let part = event.part;
    // From the last, so that the parts before keep their places.
    let mut changed: Vec<Event> = events(&doc).0.into_iter().filter(|e| e.uid == *uid && e.replaces.is_some()).collect();
    changed.sort_by_key(|e| std::cmp::Reverse(e.part));
    let mut pending: Vec<(usize, Event, Draft)> = Vec::new();
    for one in changed {
        let edited = one.part == occurrence.part;
        let mut to = apply(&one, edited);
        if edited {
            (to.start, to.end) = (draft.start.clone(), draft.end.clone());
        }
        let same = to.title == one.title && to.place == one.place && to.notes == one.notes && to.reminders == one.reminders && to.start == one.start && to.end == one.end;
        if !same {
            pending.push((one.part, one, to));
        }
    }
    pending.push((part, find(&doc, |e| e.part == part)?, whole));
    pending.sort_by_key(|(part, ..)| std::cmp::Reverse(*part));
    for (at, was, to) in pending {
        write(&mut doc, at, Some(&was), &to, now);
    }
    match &repeat {
        _ if repeat == event.repeat => {}
        Some(rule) => doc.set(part, Line::new("RRULE", &[], rule)),
        None => {
            for name in ["RRULE", "RDATE", "EXDATE", "EXRULE"] {
                doc.remove(part, name);
            }
        }
    }
    if new_rule {
        // Changed occurrences the new rule doesn't have would otherwise
        // linger as events of their own.
        let event = master(&doc, uid)?;
        let gone = |key: &Stamp| {
            let at = key.naive_like(&event.start, here);
            !starts(&event, at + Duration::days(1), here).0.iter().any(|s| s.same(key, here))
        };
        while let Some(stale) = events(&doc).0.into_iter().find(|e| e.uid == *uid && e.replaces.as_ref().is_some_and(gone)) {
            doc.remove_part(stale.part);
        }
    }
    define_zones(&mut doc);
    Ok(doc)
}

/// The rule for a series that moved. A weekly one's days move with it; which
/// day of the month "the last Friday" becomes isn't ours to guess.
fn move_rule(rule: &str, old: &Stamp, new: &Stamp, by: Duration, days: i64, here: Tz) -> Result<String> {
    const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let mut rule = Rule::read(rule);
    let until = rule.until(old, here);
    if days != 0 && rule.has_days() {
        let moved: Option<Vec<&str>> = rule.get("BYDAY").and_then(|list| {
            list.split(',').map(|d| DAYS.iter().position(|n| n.eq_ignore_ascii_case(d)).map(|n| DAYS[(n as i64 + days).rem_euclid(7) as usize])).collect()
        });
        let only_days = { let mut r = rule.clone(); r.remove("BYDAY"); !r.has_days() };
        let weekly = rule.get("FREQ").is_some_and(|f| f.eq_ignore_ascii_case("WEEKLY"));
        // Every other week, a day that crosses into the next week changes
        // which weeks count.
        let every = rule.get("INTERVAL").is_none_or(|n| n == "1");
        match moved {
            Some(list) if weekly && only_days && (every || list.len() == 1) => rule.set("BYDAY", &list.join(",")),
            _ => return Err(Error::CannotMove),
        }
    }
    if let Some(until) = until {
        let last: NaiveDateTime = if old.is_day() || until.time() == chrono::NaiveTime::from_hms_opt(23, 59, 59).unwrap() {
            until + Duration::days(days)
        } else {
            until + by
        };
        rule.set_until(last, new, here);
    }
    Ok(rule.text())
}

/// The series cut short, its last occurrence the one before `key`.
fn stop_before(doc: &Document, uid: &str, key: &Stamp, now: Now) -> Result<Document> {
    let here = now.here;
    let mut doc = doc.clone();
    let event = master(&doc, uid)?;
    let cut = key.naive_like(&event.start, here);
    let late = |s: &Stamp| s.naive_like(&event.start, here) >= cut;
    while let Some(gone) = events(&doc).0.into_iter().find(|e| e.uid == *uid && e.replaces.as_ref().is_some_and(late)) {
        doc.remove_part(gone.part);
    }
    let event = master(&doc, uid)?;
    if let Some(rule) = &event.repeat {
        let mut rule = Rule::read(rule);
        let last = if event.start.is_day() { cut - Duration::days(1) } else { cut - Duration::seconds(1) };
        rule.set_until(last, &event.start, here);
        doc.set(event.part, Line::new("RRULE", &[], &rule.text()));
    }
    keep(&mut doc, &event, here, |at| at < cut);
    stamp(&mut doc, event.part, now);
    Ok(doc)
}

/// The series from `key` on, as a file of its own.
fn rest_of(doc: &Document, uid: &str, key: &Stamp, new_uid: &str, now: Now) -> Result<Document> {
    let here = now.here;
    let mut doc = doc.clone();
    let event = master(&doc, uid)?;
    let cut = key.naive_like(&event.start, here);
    let before = starts(&event, cut - Duration::seconds(1), here).0.len();
    // Nothing of other events that share the file, nor what came before.
    while let Some(gone) = events(&doc)
        .0
        .into_iter()
        .find(|e| e.uid != uid || e.replaces.as_ref().is_some_and(|k| k.naive_like(&event.start, here) < cut))
    {
        doc.remove_part(gone.part);
    }
    for e in events(&doc).0 {
        doc.set(e.part, Line::new("UID", &[], new_uid));
    }
    let event = master(&doc, new_uid)?;
    let long = event.end.naive_like(&event.start, here) - event.start.naive();
    let start = event.start.at(cut);
    doc.remove(event.part, "DURATION");
    doc.set(event.part, start.line("DTSTART"));
    doc.set(event.part, start.at(cut + long).line("DTEND"));
    if let Some(rule) = &event.repeat {
        let mut rule = Rule::read(rule);
        if let Some(count) = rule.get("COUNT").and_then(|n| n.parse::<usize>().ok()) {
            rule.set("COUNT", &count.saturating_sub(before).max(1).to_string());
            doc.set(event.part, Line::new("RRULE", &[], &rule.text()));
        }
    }
    keep(&mut doc, &event, here, |at| at >= cut);
    Ok(doc)
}

/// Keep only the skipped and extra dates that pass.
fn keep(doc: &mut Document, event: &Event, here: Tz, test: impl Fn(NaiveDateTime) -> bool) {
    for (name, stamps) in [("EXDATE", &event.skipped), ("RDATE", &event.extra)] {
        let (stay, go): (Vec<&Stamp>, Vec<&Stamp>) = stamps.iter().partition(|s| test(s.naive_like(&event.start, here)));
        if go.is_empty() {
            continue;
        }
        doc.remove(event.part, name);
        for s in stay {
            doc.add(event.part, s.line(name));
        }
    }
}

/// Write what differs between the event and the draft, and nothing else.
/// The repeat is the caller's to write.
fn write(doc: &mut Document, part: usize, was: Option<&Event>, draft: &Draft, now: Now) {
    let before = |get: fn(&Event) -> &String| was.map(get).cloned().unwrap_or_default();
    for (name, old, new) in [
        ("SUMMARY", before(|e| &e.title), &draft.title),
        ("LOCATION", before(|e| &e.place), &draft.place),
        ("DESCRIPTION", before(|e| &e.notes), &draft.notes),
    ] {
        if old == *new {
            continue;
        }
        if new.is_empty() {
            doc.remove(part, name);
        } else {
            doc.set(part, Line::new(name, &[], &escape(new)));
        }
    }
    if let Some(was) = was {
        if was.start != draft.start {
            doc.set(part, draft.start.line("DTSTART"));
        }
        if was.end != draft.end || was.start != draft.start {
            doc.remove(part, "DURATION");
            doc.set(part, draft.end.line("DTEND"));
        }
    }
    let old: Vec<i64> = was.map(|e| e.reminders.clone()).unwrap_or_default();
    if old != draft.reminders {
        let mut alarms: Vec<usize> = reminders(doc, part).into_iter().map(|(p, _)| p).collect();
        alarms.reverse();
        for alarm in alarms {
            doc.remove_part(alarm);
        }
        for minutes in &draft.reminders {
            let sign = if *minutes > 0 { "-" } else { "" };
            let alarm = vec![
                Line::new("BEGIN", &[], "VALARM"),
                Line::new("ACTION", &[], "DISPLAY"),
                Line::new("DESCRIPTION", &[], &escape(&draft.title)),
                Line::new("TRIGGER", &[], &format!("{sign}PT{}M", minutes.abs())),
                Line::new("END", &[], "VALARM"),
            ];
            doc.insert(doc.parts()[part].end, alarm);
        }
    }
    stamp(doc, part, now);
}

/// Note that the event changed, so other programs take the newer one.
fn stamp(doc: &mut Document, part: usize, now: Now) {
    doc.set(part, now.line("DTSTAMP"));
    doc.set(part, now.line("LAST-MODIFIED"));
    let sequence = doc.get(part, "SEQUENCE").and_then(|l| l.value.trim().parse::<u32>().ok());
    if let Some(n) = sequence {
        doc.set(part, Line::new("SEQUENCE", &[], &n.saturating_add(1).to_string()));
    }
}

/// Define the time zones the file names but doesn't define, as the standard
/// asks.
fn define_zones(doc: &mut Document) {
    let zones = Zones::of(doc);
    let defined: Vec<String> = doc.find("VTIMEZONE").into_iter().filter_map(|p| doc.get(p, "TZID")).map(|l| l.text()).collect();
    let mut wanted: Vec<(String, String)> = doc
        .lines()
        .iter()
        .filter_map(|l| Some((l.param("TZID")?.to_string(), l.value.clone())))
        .filter(|(id, _)| !defined.contains(id) && matches!(zones.get(id), Zone::Named(name, tz) if name == tz.name()))
        .collect();
    wanted.sort();
    wanted.dedup_by(|a, b| a.0 == b.0);
    for (id, at) in wanted {
        let small = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID={id}:{at}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
        let Ok(mut made) = calcard::icalendar::ICalendar::parse(small) else { continue };
        made.add_missing_timezones();
        let Ok(made) = Document::parse(&made.to_string()) else { continue };
        let Some(&zone) = made.find("VTIMEZONE").first() else { continue };
        let at = doc.find("VEVENT").first().map(|&p| doc.parts()[p].begin);
        if let Some(at) = at {
            doc.insert(at, made.slice(zone));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repeat::between;
    use chrono::NaiveDate;

    const HERE: Tz = Tz::America__New_York;
    const ODD: &str = "X-KEEP;X=\"a;b\":this\\, too\r\n";

    fn now() -> Now {
        Now { at: "2026-12-10T16:00:00Z".parse().unwrap(), here: HERE }
    }

    fn at(s: &str) -> Stamp {
        Stamp::At(NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap(), Zone::named(HERE))
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn draft(title: &str, start: &str, end: &str, repeat: Option<&str>) -> Draft {
        let when = |s: &str| if s.len() == 10 { Stamp::Day(day(s)) } else { at(s) };
        Draft { title: title.into(), place: String::new(), notes: String::new(), start: when(start), end: when(end), repeat: repeat.map(Into::into), reminders: vec![10] }
    }

    fn list(doc: &Document) -> Vec<String> {
        let (found, unread) = between(doc, day("2026-01-01"), day("2027-01-01"), HERE);
        assert_eq!(unread, []);
        found.iter().map(|o| format!("{} {}", o.from.format("%m-%d %H:%M"), o.title)).collect()
    }

    fn nth(doc: &Document, n: usize) -> (Occurrence, Draft) {
        let o = between(doc, day("2026-01-01"), day("2027-01-01"), HERE).0[n].clone();
        let d = Draft::of(doc, &o).unwrap();
        (o, d)
    }

    /// Daily at nine for five days from 6 December, with a line of its own
    /// that Reckoning doesn't know.
    fn daily() -> Document {
        let doc = create("u", &draft("Walk", "2026-12-06 09:00", "2026-12-06 10:00", Some("FREQ=DAILY;COUNT=5")), now()).unwrap();
        Document::parse(&doc.text().replace("SUMMARY", &format!("{ODD}SUMMARY"))).unwrap()
    }

    fn edit(doc: &Document, n: usize, scope: Scope, f: impl Fn(&mut Draft)) -> Change {
        let (o, mut d) = nth(doc, n);
        f(&mut d);
        change(doc, &o, &d, scope, now()).unwrap()
    }

    #[test]
    fn a_new_event_is_read_back_as_it_was_written() {
        let mut d = draft("Tea, cakes; more\\", "2026-12-10 14:00", "2026-12-10 15:00", Some("FREQ=WEEKLY"));
        d.place = "Bag End\nHobbiton".into();
        let doc = create("u", &d, now()).unwrap();
        let (_, back) = nth(&doc, 0);
        assert_eq!(back, d);
        assert_eq!(doc.find("VTIMEZONE").len(), 1);
        assert!(doc.text().ends_with("END:VCALENDAR\r\n"));
    }

    #[test]
    fn saving_without_changing_anything_only_stamps_the_time() {
        let doc = daily();
        let saved = edit(&doc, 0, Scope::All, |_| {}).doc.unwrap();
        let differ: Vec<_> = saved.text().lines().filter(|l| !doc.text().contains(l)).map(str::to_string).collect();
        assert!(differ.iter().all(|l| l.starts_with("LAST-MODIFIED") || l.starts_with("DTSTAMP")), "{differ:?}");
    }

    #[test]
    fn this_event_only() {
        let doc = edit(&daily(), 2, Scope::This, |d| {
            d.title = "Run".into();
            d.start = at("2026-12-08 11:00");
            d.end = at("2026-12-08 12:00");
        })
        .doc
        .unwrap();
        assert_eq!(list(&doc), ["12-06 09:00 Walk", "12-07 09:00 Walk", "12-08 11:00 Run", "12-09 09:00 Walk", "12-10 09:00 Walk"]);
        // Changed again, it's the same one that changes.
        let doc = edit(&doc, 2, Scope::This, |d| d.title = "Swim".into()).doc.unwrap();
        assert_eq!(list(&doc)[2], "12-08 11:00 Swim");
        assert_eq!(doc.find("VEVENT").len(), 2);
        assert_eq!(doc.text().matches(ODD).count(), 2);
    }

    #[test]
    fn every_event_moves_with_the_one_that_was_moved() {
        let doc = edit(&daily(), 1, Scope::This, |d| d.title = "Run".into()).doc.unwrap();
        let (o, _) = nth(&doc, 3);
        let doc = delete(&doc, &o, Scope::This, now()).unwrap().doc.unwrap();
        let doc = edit(&doc, 2, Scope::All, |d| {
            d.start = at("2026-12-08 08:30");
            d.end = at("2026-12-08 09:30");
        })
        .doc
        .unwrap();
        // The changed one keeps the time it was given; the deleted one stays
        // deleted.
        assert_eq!(list(&doc), ["12-06 08:30 Walk", "12-07 09:00 Run", "12-08 08:30 Walk", "12-10 08:30 Walk"]);
    }

    #[test]
    fn this_and_later() {
        let change = edit(&daily(), 2, Scope::Later, |d| d.title = "Run".into());
        assert_eq!(list(&change.doc.unwrap()), ["12-06 09:00 Walk", "12-07 09:00 Walk"]);
        let (uid, rest) = change.added.unwrap();
        assert_ne!(uid, "u");
        assert_eq!(list(&rest), ["12-08 09:00 Run", "12-09 09:00 Run", "12-10 09:00 Run"]);
        assert!(rest.text().contains(ODD));
    }

    #[test]
    fn this_and_later_moved_to_another_time() {
        let change = edit(&daily(), 2, Scope::Later, |d| {
            d.start = at("2026-12-09 07:00");
            d.end = at("2026-12-09 08:00");
        });
        assert_eq!(list(&change.doc.unwrap()).len(), 2);
        assert_eq!(list(&change.added.unwrap().1), ["12-09 07:00 Walk", "12-10 07:00 Walk", "12-11 07:00 Walk"]);
    }

    #[test]
    fn this_and_later_from_the_first_is_all_of_them() {
        let change = edit(&daily(), 0, Scope::Later, |d| d.title = "Run".into());
        assert!(change.added.is_none());
        assert!(list(&change.doc.unwrap()).iter().all(|l| l.ends_with("Run")));
    }

    #[test]
    fn deleting() {
        let doc = daily();
        let (o, _) = nth(&doc, 2);
        let one = delete(&doc, &o, Scope::This, now()).unwrap().doc.unwrap();
        assert_eq!(list(&one), ["12-06 09:00 Walk", "12-07 09:00 Walk", "12-09 09:00 Walk", "12-10 09:00 Walk"]);
        let later = delete(&doc, &o, Scope::Later, now()).unwrap().doc.unwrap();
        assert_eq!(list(&later), ["12-06 09:00 Walk", "12-07 09:00 Walk"]);
        assert_eq!(delete(&doc, &o, Scope::All, now()).unwrap().doc, None);
    }

    #[test]
    fn deleting_one_event_leaves_others_in_the_file() {
        let doc = daily();
        let two = doc.text().replace("END:VCALENDAR", "BEGIN:VEVENT\r\nUID:other\r\nDTSTART:20260101T090000\r\nEND:VEVENT\r\nEND:VCALENDAR");
        let doc = Document::parse(&two).unwrap();
        let (o, _) = nth(&doc, 2);
        assert_eq!(list(&delete(&doc, &o, Scope::All, now()).unwrap().doc.unwrap()).len(), 1);
        // Splitting the series doesn't copy it into the new file.
        assert_eq!(list(&edit(&doc, 2, Scope::Later, |_| {}).added.unwrap().1).len(), 4);
    }

    #[test]
    fn weekly_days_move_and_monthly_ones_refuse() {
        let weekly = create("u", &draft("Class", "2026-12-07 09:00", "2026-12-07 10:00", Some("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4")), now()).unwrap();
        let moved = |d: &mut Draft| {
            d.start = at("2026-12-08 09:00");
            d.end = at("2026-12-08 10:00");
        };
        let doc = edit(&weekly, 0, Scope::All, moved).doc.unwrap();
        assert_eq!(list(&doc), ["12-08 09:00 Class", "12-10 09:00 Class", "12-15 09:00 Class", "12-17 09:00 Class"]);
        let monthly = create("u", &draft("Rent", "2026-12-07 09:00", "2026-12-07 10:00", Some("FREQ=MONTHLY;BYDAY=1MO")), now()).unwrap();
        let (o, mut d) = nth(&monthly, 0);
        moved(&mut d);
        assert!(matches!(change(&monthly, &o, &d, Scope::All, now()), Err(Error::CannotMove)));
        // Its time of day can still change.
        d.start = at("2026-12-07 11:00");
        d.end = at("2026-12-07 12:00");
        assert!(change(&monthly, &o, &d, Scope::All, now()).is_ok());
    }

    #[test]
    fn a_series_with_an_end_keeps_its_last_one_when_moved_later() {
        let doc = create("u", &draft("Walk", "2026-12-06 09:00", "2026-12-06 10:00", Some("FREQ=DAILY;UNTIL=20261208T140000Z")), now()).unwrap();
        assert_eq!(list(&doc).len(), 3);
        let doc = edit(&doc, 0, Scope::All, |d| {
            d.start = at("2026-12-06 18:00");
            d.end = at("2026-12-06 19:00");
        })
        .doc
        .unwrap();
        assert_eq!(list(&doc).len(), 3);
    }

    #[test]
    fn to_all_day_and_to_once() {
        let doc = edit(&daily(), 0, Scope::All, |d| {
            d.start = Stamp::Day(day("2026-12-06"));
            d.end = Stamp::Day(day("2026-12-07"));
        })
        .doc
        .unwrap();
        assert_eq!(list(&doc).len(), 5);
        assert!(nth(&doc, 4).0.start.is_day());
        let doc = edit(&doc, 0, Scope::All, |d| d.repeat = None).doc.unwrap();
        assert_eq!(list(&doc).len(), 1);
    }

    #[test]
    fn a_new_rule_drops_changed_events_it_no_longer_has() {
        let doc = edit(&daily(), 1, Scope::This, |d| d.title = "Run".into()).doc.unwrap();
        let doc = edit(&doc, 0, Scope::All, |d| d.repeat = Some("FREQ=WEEKLY;COUNT=2".into())).doc.unwrap();
        assert_eq!(list(&doc), ["12-06 09:00 Walk", "12-13 09:00 Walk"]);
    }

    #[test]
    fn reminders_change_but_other_alarms_stay() {
        let text = daily().text().replace("BEGIN:VALARM", "BEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\nBEGIN:VALARM");
        let doc = Document::parse(&text).unwrap();
        let doc = edit(&doc, 0, Scope::All, |d| d.reminders = vec![60, 1440]).doc.unwrap();
        assert_eq!(nth(&doc, 0).1.reminders, [60, 1440]);
        assert_eq!(doc.find("VALARM").len(), 3);
        assert!(doc.text().contains("ACTION:EMAIL"));
    }

    #[test]
    fn nothing_typed_can_add_lines_to_the_file() {
        let mut d = draft("a\r\nEND:VEVENT\nBEGIN:VEVENT", "2026-12-10 14:00", "2026-12-10 15:00", None);
        d.notes = "\u{2028}\n:;,\"".into();
        let doc = create("u", &d, now()).unwrap();
        assert_eq!(doc.find("VEVENT").len(), 1);
        d.repeat = Some("FREQ=DAILY\r\nX-EVIL:1".into());
        assert!(matches!(create("u", &d, now()), Err(Error::Repeat(_))));
    }

    #[test]
    fn changing_all_from_a_changed_one_carries_only_the_change() {
        let doc = edit(&daily(), 1, Scope::This, |d| {
            d.title = "Run".into();
            d.reminders = vec![60];
            d.start = at("2026-12-07 15:00");
            d.end = at("2026-12-07 15:30");
        })
        .doc
        .unwrap();
        let doc = edit(&doc, 1, Scope::All, |d| d.place = "The park".into()).doc.unwrap();
        assert_eq!(list(&doc), ["12-06 09:00 Walk", "12-07 15:00 Run", "12-08 09:00 Walk", "12-09 09:00 Walk", "12-10 09:00 Walk"]);
        for n in 0..5 {
            let (o, d) = nth(&doc, n);
            assert_eq!((d.place.as_str(), d.reminders, o.until - o.from), ("The park", vec![if n == 1 { 60 } else { 10 }], Duration::minutes(if n == 1 { 30 } else { 60 })), "{n}");
        }
    }

    #[test]
    fn renaming_all_renames_one_that_only_moved() {
        let doc = edit(&daily(), 1, Scope::This, |d| {
            d.start = at("2026-12-07 15:00");
            d.end = at("2026-12-07 16:00");
        })
        .doc
        .unwrap();
        let doc = edit(&doc, 0, Scope::All, |d| d.title = "Run".into()).doc.unwrap();
        assert!(list(&doc).iter().all(|l| l.ends_with("Run")), "{:?}", list(&doc));
    }

    #[test]
    fn events_sharing_an_id_are_told_apart() {
        let one = |t: &str, d: &str| format!("BEGIN:VEVENT\r\nUID:u\r\nSUMMARY:{t}\r\nDTSTART:202612{d}T090000\r\nEND:VEVENT\r\n");
        let doc = Document::parse(&format!("BEGIN:VCALENDAR\r\n{}{}END:VCALENDAR\r\n", one("First", "01"), one("Second", "02"))).unwrap();
        let renamed = edit(&doc, 1, Scope::All, |d| d.title = "New".into()).doc.unwrap();
        assert_eq!(list(&renamed), ["12-01 09:00 First", "12-02 09:00 New"]);
        let (o, _) = nth(&doc, 1);
        assert_eq!(list(&delete(&doc, &o, Scope::All, now()).unwrap().doc.unwrap()), ["12-01 09:00 First"]);
        let twice = Document::parse(&doc.text().replace("SUMMARY", "RRULE:FREQ=DAILY;COUNT=2\r\nSUMMARY")).unwrap();
        let (o, d) = nth(&twice, 1);
        assert!(matches!(change(&twice, &o, &d, Scope::Later, now()), Err(Error::SharedId)));
    }

    #[test]
    fn an_end_before_the_start_is_refused() {
        assert!(create("u", &draft("x", "2026-12-10 14:00", "2026-12-10 13:00", None), now()).is_err());
        assert!(create("u", &draft("x", "2026-12-10", "2026-12-10", None), now()).is_err());
        assert!(create("u", &draft("x", "2026-12-10", "2026-12-10 13:00", None), now()).is_err());
    }
}
