//! Calendar files in and out.

use std::collections::BTreeMap;

use crate::text::{Document, Line};
use crate::{Error, Result};

/// A calendar file, taken apart into one file per event.
#[derive(Debug, Default)]
pub struct Incoming {
    pub events: Vec<(String, Document)>,
    /// Tasks and the like, which Reckoning doesn't keep.
    pub left_out: usize,
}

/// The largest file taken in.
pub const LARGEST: usize = 64 * 1024 * 1024;

/// Every event in a file, each with what belongs to it: its changed
/// occurrences and the time zones it names.
pub fn import(text: &str) -> Result<Incoming> {
    if text.len() > LARGEST {
        return Err(Error::NotCalendar("it is too large".into()));
    }
    let doc = Document::parse(text)?;
    let mut incoming = Incoming::default();
    let mut groups: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for calendar in doc.find("VCALENDAR") {
        for part in doc.children(calendar) {
            match doc.parts()[part].name.as_str() {
                "VEVENT" => {
                    let uid = doc.get(part, "UID").map(|l| l.value.trim().to_string()).filter(|u| !u.is_empty());
                    // Without an id of its own it gets one made from what it
                    // says, so a second import finds the same event.
                    let uid = uid.unwrap_or_else(|| {
                        let says: String = doc.slice(part).iter().map(|l| format!("{}:{}\n", l.name, l.value)).collect();
                        uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, says.as_bytes()).to_string()
                    });
                    groups.entry(uid).or_default().push((calendar, part));
                }
                "VTIMEZONE" => {}
                _ => incoming.left_out += 1,
            }
        }
    }
    for (uid, parts) in groups {
        let mut lines = vec![
            Line::new("BEGIN", &[], "VCALENDAR"),
            Line::new("VERSION", &[], "2.0"),
            Line::new("PRODID", &[], "-//FellowshipOS//Reckoning//EN"),
        ];
        let mut body: Vec<Line> = Vec::new();
        for &(_, part) in &parts {
            let mut slice = doc.slice(part);
            if doc.get(part, "UID").is_none_or(|l| l.value.trim().is_empty()) {
                slice.retain(|l| l.name != "UID");
                slice.insert(1, Line::new("UID", &[], &uid));
            }
            body.extend(slice);
        }
        for zone in doc.find("VTIMEZONE") {
            let ours = doc.parts()[zone].parent == Some(parts[0].0);
            // Escaped where it's defined, quoted where it's used.
            let id = doc.get(zone, "TZID").map(|l| l.text());
            if ours && id.is_some_and(|id| body.iter().any(|l| l.param("TZID") == Some(id.as_str()))) {
                lines.extend(doc.slice(zone));
            }
        }
        lines.extend(body);
        lines.push(Line::new("END", &[], "VCALENDAR"));
        incoming.events.push((uid, Document::from_lines(lines)?));
    }
    Ok(incoming)
}

/// Several files as one, each time zone defined once.
pub fn export<'a>(docs: impl IntoIterator<Item = &'a Document>) -> String {
    let mut zones: BTreeMap<String, Vec<Line>> = BTreeMap::new();
    let mut body = Vec::new();
    for doc in docs {
        for calendar in doc.find("VCALENDAR") {
            for part in doc.children(calendar) {
                if doc.parts()[part].name == "VTIMEZONE" {
                    let id = doc.get(part, "TZID").map(|l| l.value.clone()).unwrap_or_default();
                    zones.entry(id).or_insert_with(|| doc.slice(part));
                } else {
                    body.extend(doc.slice(part));
                }
            }
        }
    }
    let mut lines = vec![
        Line::new("BEGIN", &[], "VCALENDAR"),
        Line::new("VERSION", &[], "2.0"),
        Line::new("PRODID", &[], "-//FellowshipOS//Reckoning//EN"),
    ];
    lines.extend(zones.into_values().flatten());
    lines.extend(body);
    lines.push(Line::new("END", &[], "VCALENDAR"));
    Document::from_lines(lines).expect("whole parts make a whole file").text()
}
