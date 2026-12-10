//! Which reminders to show, and which have been shown. Kept on disk, so one
//! that came due while the computer slept or was off still shows, once.

use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use reckoning_common::clock;
use serde::{Deserialize, Serialize};

use crate::books::{Books, Reminder};

const SNOOZE_MINUTES: i64 = 10;
/// How far back a missed reminder is still shown, and how many at most
/// before they're told in one.
const MISSED_HOURS: i64 = 24;
const AT_ONCE: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub title: String,
    pub place: String,
    /// None for a note that stands for several.
    pub start: Option<NaiveDateTime>,
    pub all_day: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Reminding {
    /// Everything due up to here has been shown.
    shown_to: Option<DateTime<Utc>>,
    snoozed: Vec<(DateTime<Utc>, Note)>,
    /// By notification, what's on screen.
    on_screen: HashMap<u32, Note>,
}

impl Reminding {
    pub fn load(path: &Path) -> Reminding {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let part = path.with_extension("tmp");
        std::fs::write(&part, serde_json::to_string(self)?)?;
        std::fs::rename(part, path)
    }

    /// What to show now.
    pub fn due(&mut self, books: &Books, now: DateTime<Utc>) -> Vec<Note> {
        let oldest = now - Duration::hours(MISSED_HOURS);
        // The first time, nothing has been missed. A clock set back has
        // nothing new to show until it catches up, but not for ever.
        let from = self.shown_to.filter(|t| *t <= now + Duration::hours(1)).unwrap_or(now).max(oldest);
        let mut notes: Vec<Note> = if from < now { books.reminders(from, now).into_iter().map(Note::from).collect() } else { Vec::new() };
        self.shown_to = Some(from.max(now));
        let (ready, waiting) = std::mem::take(&mut self.snoozed).into_iter().partition(|(until, _)| *until <= now);
        self.snoozed = waiting;
        notes.extend(ready.into_iter().map(|(_, note)| note));
        notes.dedup();
        if notes.len() > AT_ONCE {
            let names: Vec<&str> = notes.iter().map(|n| n.title.as_str()).take(AT_ONCE).collect();
            let rest = notes.len() - names.len();
            return vec![Note { title: format!("{} reminders", notes.len()), place: format!("{} and {rest} more", names.join(", ")), start: None, all_day: false }];
        }
        notes
    }

    pub fn showing(&mut self, id: u32, note: Note) {
        self.on_screen.insert(id, note);
    }

    pub fn snooze(&mut self, id: u32, now: DateTime<Utc>) -> bool {
        let Some(note) = self.on_screen.remove(&id) else { return false };
        self.snoozed.push((now + Duration::minutes(SNOOZE_MINUTES), note));
        true
    }

    /// The notification is gone; what it was for, if it was ours.
    pub fn closed(&mut self, id: u32) -> Option<Note> {
        self.on_screen.remove(&id)
    }
}

impl From<Reminder> for Note {
    fn from(r: Reminder) -> Note {
        Note { title: r.title, place: r.place, start: Some(r.start), all_day: r.all_day }
    }
}

impl Note {
    /// "Today at 2 PM", and the place below.
    pub fn body(&self, now: NaiveDateTime, full: bool) -> String {
        let Some(start) = self.start else { return self.place.clone() };
        let day = match (start.date() - now.date()).num_days() {
            0 => "Today".to_string(),
            1 => "Tomorrow".into(),
            -1 => "Yesterday".into(),
            2..=6 => start.format("%A").to_string(),
            _ => start.format("%A, %B %-d").to_string(),
        };
        let when = if self.all_day { day } else { format!("{day} at {}", clock::time(start.time(), full)) };
        if self.place.is_empty() { when } else { format!("{when}\n{}", self.place) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reckoning_common::Details;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    /// Tea at two on the 10th, a reminder ten minutes before.
    fn books(count: usize) -> (tempfile::TempDir, Books, DateTime<Utc>) {
        let dir = tempfile::tempdir().unwrap();
        let mut books = Books::open(dir.path()).unwrap();
        for n in 0..count {
            books
                .create(&Details {
                    calendar: "personal".into(),
                    title: format!("Tea {n}"),
                    place: String::new(),
                    notes: String::new(),
                    start: at("2026-12-10 14:00"),
                    end: at("2026-12-10 15:00"),
                    all_day: false,
                    repeat: None,
                    reminders: vec![10],
                })
                .unwrap();
        }
        let here = clock::zone();
        let due = reckoning_core::time::Zone::named(here).instant(at("2026-12-10 13:50"), here);
        (dir, books, due)
    }

    #[test]
    fn shown_once_when_due() {
        let (_dir, books, due) = books(1);
        let mut r = Reminding::default();
        assert!(r.due(&books, due - Duration::seconds(20)).is_empty());
        assert_eq!(r.due(&books, due + Duration::seconds(5)).len(), 1);
        assert!(r.due(&books, due + Duration::seconds(20)).is_empty());
    }

    #[test]
    fn one_missed_while_away_shows_once_on_return() {
        let (dir, books, due) = books(1);
        let file = dir.path().join("state.json");
        let mut r = Reminding::default();
        r.due(&books, due - Duration::hours(2));
        r.save(&file).unwrap();
        let mut r = Reminding::load(&file);
        assert_eq!(r.due(&books, due + Duration::hours(5)).len(), 1);
        assert!(r.due(&books, due + Duration::hours(6)).is_empty());
        // Too long ago to be any use.
        let mut r = Reminding::load(&file);
        assert!(r.due(&books, due + Duration::hours(30)).is_empty());
    }

    #[test]
    fn many_missed_are_told_in_one() {
        let (_dir, books, due) = books(7);
        let mut r = Reminding::default();
        r.due(&books, due - Duration::hours(1));
        let notes = r.due(&books, due + Duration::hours(1));
        assert_eq!((notes.len(), notes[0].title.as_str()), (1, "7 reminders"));
    }

    #[test]
    fn snoozing() {
        let (_dir, books, due) = books(1);
        let mut r = Reminding::default();
        r.due(&books, due - Duration::seconds(1));
        let note = r.due(&books, due).remove(0);
        r.showing(4, note.clone());
        assert!(!r.snooze(99, due));
        assert!(r.snooze(4, due));
        assert!(r.due(&books, due + Duration::minutes(9)).is_empty());
        assert_eq!(r.due(&books, due + Duration::minutes(10)), [note]);
    }

    #[test]
    fn a_clock_set_far_back_still_reminds() {
        let (_dir, books, due) = books(1);
        let mut r = Reminding::default();
        r.due(&books, due + Duration::days(300));
        r.due(&books, due - Duration::seconds(1));
        assert_eq!(r.due(&books, due + Duration::seconds(5)).len(), 1);
    }

    #[test]
    fn words() {
        let note = Note { title: "Tea".into(), place: "Bag End".into(), start: Some(at("2026-12-10 14:30")), all_day: false };
        assert_eq!(note.body(at("2026-12-10 09:00"), false), "Today at 2:30 PM\nBag End");
        assert_eq!(note.body(at("2026-12-09 23:00"), true), "Tomorrow at 14:30\nBag End");
        assert_eq!(Note { all_day: true, place: String::new(), ..note }.body(at("2026-12-07 09:00"), false), "Thursday");
    }
}
