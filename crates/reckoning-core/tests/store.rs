use std::fs;
use std::os::unix::fs::PermissionsExt;

use chrono::NaiveDate;
use chrono_tz::Tz;
use reckoning_core::edit::{Change, Draft, Now, Scope, change, create};
use reckoning_core::repeat::between;
use reckoning_core::store::Store;
use reckoning_core::text::Document;
use reckoning_core::time::Stamp;
use reckoning_core::{Error, transfer};

const NOW: fn() -> Now = || Now { at: "2026-12-10T16:00:00Z".parse().unwrap(), here: Tz::America__New_York };

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
}

fn event(uid: &str, title: &str, repeat: Option<&str>) -> Document {
    let draft = Draft {
        title: title.into(),
        place: String::new(),
        notes: String::new(),
        start: Stamp::Day(day(10)),
        end: Stamp::Day(day(11)),
        repeat: repeat.map(Into::into),
        reminders: vec![],
    };
    create(uid, &draft, NOW()).unwrap()
}

fn store() -> (tempfile::TempDir, Store, String) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("calendars")).unwrap();
    let id = store.add_calendar("Home & Family", Some("#C5A465")).unwrap().id;
    (dir, store, id)
}

#[test]
fn calendars_keep_their_name_and_colour() {
    let (_dir, store, id) = store();
    assert_eq!(id, "home---family");
    assert_eq!(store.add_calendar("Home & Family", None).unwrap().id, "home---family-2");
    let all = store.calendars().unwrap();
    assert_eq!((all.len(), all[0].name.as_str(), all[0].colour.as_deref()), (2, "Home & Family", Some("#C5A465")));
}

#[test]
fn only_their_owner_can_read_them() {
    let (dir, store, id) = store();
    let entry = store.add(&id, "a", &event("a", "Tea", None)).unwrap();
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&entry.path), mode(&dir.path().join("calendars"))), (0o600, 0o700));
}

#[test]
fn a_change_made_elsewhere_is_never_overwritten() {
    let (_dir, store, id) = store();
    let entry = store.add(&id, "a", &event("a", "Tea", None)).unwrap();
    assert!(matches!(store.add(&id, "a", &event("a", "Other", None)), Err(Error::Conflict)));
    let elsewhere = entry.doc.text().replace("Tea", "Coffee");
    fs::write(&entry.path, &elsewhere).unwrap();
    let change = Change { doc: Some(event("a", "Cake", None)), added: None };
    assert!(matches!(store.save(&id, &entry, &change), Err(Error::Conflict)));
    assert!(matches!(store.save(&id, &entry, &Change { doc: None, added: None }), Err(Error::Conflict)));
    assert_eq!(fs::read_to_string(&entry.path).unwrap(), elsewhere);
    fs::remove_file(&entry.path).unwrap();
    assert!(matches!(store.save(&id, &entry, &change), Err(Error::Missing)));
}

#[test]
fn a_split_series_becomes_two_files() {
    let (_dir, store, id) = store();
    let entry = store.add(&id, "a", &event("a", "Tea", Some("FREQ=DAILY;COUNT=5"))).unwrap();
    let third = between(&entry.doc, day(12), day(13), Tz::UTC).0.remove(0);
    let mut draft = Draft::of(&entry.doc, &third).unwrap();
    draft.title = "Cake".into();
    let split = change(&entry.doc, &third, &draft, Scope::Later, NOW()).unwrap();
    store.save(&id, &entry, &split).unwrap();
    let (entries, broken) = store.load(&id).unwrap();
    assert_eq!((entries.len(), broken.len()), (2, 0));
    let total: usize = entries.iter().map(|e| between(&e.doc, day(1), day(31), Tz::UTC).0.len()).sum();
    assert_eq!(total, 5);
    // Nothing half-written is left behind.
    let names: Vec<_> = fs::read_dir(entry.path.parent().unwrap()).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert!(!names.iter().any(|n| n.to_string_lossy().ends_with(".tmp")), "{names:?}");
}

#[test]
fn broken_files_are_reported_and_left_alone() {
    let (_dir, store, id) = store();
    let entry = store.add(&id, "a", &event("a", "Tea", None)).unwrap();
    let folder = entry.path.parent().unwrap();
    fs::write(folder.join("bad.ics"), "BEGIN:VCALENDAR\nBEGIN:VEVENT").unwrap();
    fs::write(folder.join("latin.ics"), b"BEGIN:VCALENDAR\nX:caf\xe9\nEND:VCALENDAR\n").unwrap();
    std::os::unix::fs::symlink("/dev/zero", folder.join("link.ics")).unwrap();
    let (entries, broken) = store.load(&id).unwrap();
    assert_eq!((entries.len(), broken.len()), (1, 3));
    assert!(folder.join("bad.ics").exists());
}

#[test]
fn an_id_cant_reach_outside_its_folder() {
    let (dir, store, id) = store();
    for uid in ["../../escape", "/etc/passwd", ".hidden", "a/b", "", &"x".repeat(500)] {
        let entry = store.add(&id, uid, &event("z", "Tea", None)).unwrap();
        assert_eq!(entry.path.parent().unwrap(), dir.path().join("calendars").join(&id));
    }
    for calendar in ["..", "", "a/b", ".hidden"] {
        assert!(store.load(calendar).is_err());
    }
}

#[test]
fn importing_twice_adds_nothing_the_second_time() {
    let (_dir, store, id) = store();
    let text = "BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:Mine\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0100\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
                BEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID=Mine:20261210T090000\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\n\
                BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID;TZID=Mine:20261211T090000\r\nDTSTART;TZID=Mine:20261211T100000\r\nEND:VEVENT\r\n\
                BEGIN:VEVENT\r\nSUMMARY:No id\r\nDTSTART:20261210T090000\r\nEND:VEVENT\r\n\
                BEGIN:VTODO\r\nUID:t\r\nEND:VTODO\r\nEND:VCALENDAR";
    let first = store.import(&id, text).unwrap();
    assert_eq!((first.added, first.already, first.left_out, first.failed.len()), (2, 0, 1, 0));
    let second = store.import(&id, text).unwrap();
    assert_eq!((second.added, second.already), (0, 2));
    // Out and into another calendar: the same again.
    let other = store.add_calendar("Other", None).unwrap().id;
    let out = store.export(&id).unwrap();
    assert_eq!(out.matches("BEGIN:VTIMEZONE").count(), 1);
    assert_eq!(store.import(&other, &out).unwrap().added, 2);
    let show = |cal: &str| {
        let mut all: Vec<_> = store.load(cal).unwrap().0.iter().flat_map(|e| between(&e.doc, day(1), day(20), Tz::UTC).0).map(|o| (o.from, o.uid)).collect();
        all.sort();
        all
    };
    assert_eq!(show(&id), show(&other));
    assert_eq!(show(&id).len(), 11);
}

#[test]
fn files_that_arent_calendars_are_refused() {
    for text in ["", "hello", "<html></html>", "BEGIN:VCARD\r\nEND:VCARD\r\n"] {
        assert!(transfer::import(text).is_err(), "{text:?}");
    }
}
