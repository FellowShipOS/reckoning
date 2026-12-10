//! What a calendar file says about its events.

use chrono::Duration;

use crate::text::Document;
use crate::time::{Stamp, Zones, length};

/// One VEVENT: an event, a repeating one, or one changed occurrence of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Its position in [`Document::parts`].
    pub part: usize,
    pub uid: String,
    pub title: String,
    pub place: String,
    pub notes: String,
    pub start: Stamp,
    pub end: Stamp,
    pub repeat: Option<String>,
    pub skipped: Vec<Stamp>,
    pub extra: Vec<Stamp>,
    /// Which occurrence this replaces.
    pub replaces: Option<Stamp>,
    pub cancelled: bool,
    /// Minutes before the start. Negative: after it.
    pub reminders: Vec<i64>,
}

/// An event that couldn't be read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    pub title: String,
    pub why: String,
}

pub fn events(doc: &Document) -> (Vec<Event>, Vec<Unread>) {
    let zones = Zones::of(doc);
    let (mut found, mut unread) = (Vec::new(), Vec::new());
    for part in doc.find("VEVENT") {
        match event(doc, part, &zones) {
            Ok(event) => found.push(event),
            Err(why) => unread.push(Unread { title: words(doc, part, "SUMMARY"), why }),
        }
    }
    (found, unread)
}

fn words(doc: &Document, part: usize, name: &str) -> String {
    doc.get(part, name).map(|l| l.text()).unwrap_or_default()
}

fn event(doc: &Document, part: usize, zones: &Zones) -> Result<Event, String> {
    let stamp = |name: &str| match doc.get(part, name) {
        None => Ok(None),
        Some(line) => zones.first(line).map(Some).ok_or_else(|| format!("{name} isn't a date: {}", line.value)),
    };
    let many = |name: &str| doc.all(part, name).into_iter().flat_map(|l| zones.stamps(l)).collect();
    let start = stamp("DTSTART")?.ok_or("it has no start")?;
    let end = match stamp("DTEND")? {
        // One of the two a day and the other a time: no length to speak of.
        Some(end) if end.is_day() == start.is_day() => end,
        _ => match doc.get(part, "DURATION").and_then(|l| length(&l.value)) {
            Some((days, seconds)) => start.at(start.naive() + Duration::days(days) + Duration::seconds(seconds)),
            None if start.is_day() => start.at(start.naive() + Duration::days(1)),
            None => start.clone(),
        },
    };
    Ok(Event {
        part,
        uid: doc.get(part, "UID").map(|l| l.value.trim().to_string()).unwrap_or_default(),
        title: words(doc, part, "SUMMARY"),
        place: words(doc, part, "LOCATION"),
        notes: words(doc, part, "DESCRIPTION"),
        start,
        end,
        repeat: doc.get(part, "RRULE").map(|l| l.value.trim().to_string()),
        skipped: many("EXDATE"),
        extra: many("RDATE"),
        replaces: stamp("RECURRENCE-ID")?,
        cancelled: doc.get(part, "STATUS").is_some_and(|l| l.value.trim().eq_ignore_ascii_case("CANCELLED")),
        reminders: reminders(doc, part).into_iter().map(|(_, minutes)| minutes).collect(),
    })
}

/// The alarms Reckoning can show and change: each one's part, and how many
/// minutes before the start. An alarm that sends email, or goes by a fixed
/// time or the event's end, isn't among them and is left alone.
pub(crate) fn reminders(doc: &Document, part: usize) -> Vec<(usize, i64)> {
    doc.children(part)
        .into_iter()
        .filter(|&p| doc.parts()[p].name == "VALARM")
        .filter(|&p| doc.get(p, "ACTION").is_none_or(|l| !l.value.trim().eq_ignore_ascii_case("EMAIL")))
        .filter_map(|p| {
            let trigger = doc.get(p, "TRIGGER")?;
            if trigger.param("RELATED").is_some_and(|r| r.eq_ignore_ascii_case("END")) {
                return None;
            }
            let (days, seconds) = length(&trigger.value)?;
            Some((p, -(days * 1440 + seconds.div_euclid(60))))
        })
        .collect()
}
