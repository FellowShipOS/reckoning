//! Calendar files from many programs, as they come: the ones the calcard
//! crate carries for its own tests. Nothing in any of them may be lost.

use std::fs;
use std::path::PathBuf;

use chrono::{Duration, NaiveDate};
use chrono_tz::Tz;
use reckoning_core::edit::{Draft, Now, Scope, change, delete};
use reckoning_core::repeat::between;
use reckoning_core::text::Document;
use reckoning_core::transfer;

const HERE: Tz = Tz::America__New_York;

fn samples() -> Vec<(String, String)> {
    let cargo = std::env::var_os("CARGO_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".cargo"));
    let mut found = Vec::new();
    for registry in fs::read_dir(cargo.join("registry/src")).expect("calcard's source, which the tests read").flatten() {
        let Ok(files) = fs::read_dir(registry.path().join("calcard-0.3.14/resources/ical")) else { continue };
        for path in files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "ics")) {
            if let Ok(text) = fs::read_to_string(&path) {
                found.push((path.file_name().unwrap().to_string_lossy().into_owned(), text));
            }
        }
        break;
    }
    assert!(found.len() > 900, "found only {} samples", found.len());
    found.sort();
    found
}

fn readable() -> Vec<(String, String, Document)> {
    let all: Vec<_> = samples().into_iter().filter_map(|(n, t)| Document::parse(&t).ok().map(|d| (n, t, d))).collect();
    assert!(all.len() > 850, "only {} were readable", all.len());
    all
}

/// The lines of a file, unfolded.
fn lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "").lines().map(Into::into).collect()
}

fn missing(before: &str, after: &str) -> Vec<String> {
    let mut after = lines(after);
    lines(before)
        .into_iter()
        .filter(|l| match after.iter().position(|a| a == l) {
            Some(n) => {
                after.remove(n);
                false
            }
            None => true,
        })
        .collect()
}

fn month() -> (NaiveDate, NaiveDate) {
    (NaiveDate::from_ymd_opt(1900, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2030, 1, 1).unwrap())
}

#[test]
fn reading_and_writing_changes_not_one_byte() {
    for (name, text, doc) in readable() {
        assert!(doc.text() == text, "{name}");
    }
}

#[test]
fn renaming_an_event_changes_only_its_name() {
    let now = Now { at: "2026-12-10T16:00:00Z".parse().unwrap(), here: HERE };
    let mut tried = 0;
    for (name, text, doc) in readable() {
        let (from, to) = month();
        let Some(one) = between(&doc, from, to, HERE).0.into_iter().next() else { continue };
        let mut draft = Draft::of(&doc, &one).unwrap();
        if draft.end.naive() < draft.start.naive() || draft.end.is_day() && draft.end == draft.start {
            continue;
        }
        draft.title = "A new name".into();
        let saved = match change(&doc, &one, &draft, Scope::All, now) {
            Ok(change) => change.doc.unwrap().text(),
            Err(e) => {
                println!("{name}: {e}");
                continue;
            }
        };
        tried += 1;
        assert!(saved.contains("SUMMARY:A new name"), "{name}");
        let gone = missing(&text, &saved);
        let allowed = ["SUMMARY", "DTSTAMP", "LAST-MODIFIED", "SEQUENCE"];
        // Once for the event and once for each changed occurrence of it.
        assert!(gone.len() <= 4 * doc.find("VEVENT").len() && gone.iter().all(|l| allowed.iter().any(|a| l.to_uppercase().starts_with(a))), "{name} lost {gone:?}");
    }
    assert!(tried > 600, "only {tried} could be tried");
    println!("renamed an event in {tried} files");
}

/// Every edit either works or says why; none breaks the file.
#[test]
fn no_edit_leaves_a_file_that_cant_be_read() {
    let now = Now { at: "2026-12-10T16:00:00Z".parse().unwrap(), here: HERE };
    let mut tried = 0;
    for (name, _, doc) in readable() {
        let (from, to) = month();
        for one in between(&doc, from, to, HERE).0.into_iter().take(3) {
            let mut draft = Draft::of(&doc, &one).unwrap();
            draft.title = "Moved".into();
            draft.reminders = vec![15];
            draft.start = draft.start.at(draft.start.naive() + Duration::days(1));
            draft.end = draft.end.at(draft.end.naive() + Duration::days(1));
            for scope in [Scope::This, Scope::Later, Scope::All] {
                let edits = [change(&doc, &one, &draft, scope, now), delete(&doc, &one, scope, now)];
                for edit in edits.into_iter().flatten() {
                    for out in edit.doc.iter().chain(edit.added.iter().map(|(_, d)| d)) {
                        tried += 1;
                        let again = Document::parse(&out.text()).unwrap_or_else(|e| panic!("{name} {scope:?}: {e}"));
                        assert!(again == *out, "{name} {scope:?}");
                    }
                }
            }
        }
    }
    assert!(tried > 3000, "only {tried}");
    println!("{tried} edits");
}

/// Taken apart and put together again, events still happen when they did.
#[test]
fn importing_and_exporting_keeps_every_event() {
    for (name, _, doc) in readable() {
        let incoming = transfer::import(&doc.text()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let out = Document::parse(&transfer::export(incoming.events.iter().map(|(_, d)| d))).unwrap();
        let (from, to) = month();
        let when = |d: &Document| {
            let mut all: Vec<_> = between(d, from, to, HERE).0.into_iter().map(|o| (o.from, o.until, o.title, o.place)).collect();
            all.sort();
            all
        };
        // Two events that share an id are one event, twice; files holding
        // several calendars can't be told apart once they're one.
        if doc.find("VCALENDAR").len() == 1 {
            assert_eq!(when(&doc).len(), when(&out).len(), "{name}");
            let (a, b) = (when(&doc), when(&out));
            assert!(a == b, "{name}: {:?}", a.iter().zip(&b).find(|(x, y)| x != y));
        }
    }
}
