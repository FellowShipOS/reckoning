//! The calendars, in memory and on disk.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use chrono::{Duration, NaiveDate, NaiveDateTime, Utc};
use reckoning_common::{Calendar, Days, Details, Event, Imported, Scope, clock};
use reckoning_core::edit::{self, Change, Draft, Now};
use reckoning_core::event::{self, Unread};
use reckoning_core::repeat::{self, Occurrence};
use reckoning_core::store::{self, Entry, Store};
use reckoning_core::time::{Stamp, Zone};
use reckoning_core::transfer;

/// Why something couldn't be done, in words for the person.
pub type Outcome<T> = Result<T, String>;

struct Page {
    entry: Entry,
    reading: String,
    events: Vec<event::Event>,
    unread: Vec<Unread>,
}

struct Book {
    calendar: Calendar,
    pages: Vec<Page>,
    broken: Vec<store::Broken>,
}

pub struct Books {
    root: PathBuf,
    store: Store,
    books: Vec<Book>,
    looked: u64,
}

/// One occurrence that has reminders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub due: chrono::DateTime<Utc>,
    pub title: String,
    pub place: String,
    pub start: NaiveDateTime,
    pub all_day: bool,
}

impl Books {
    /// Opens the calendars, with one to begin with if there are none.
    pub fn open(root: &Path) -> Outcome<Books> {
        let store = Store::open(root).map_err(words)?;
        if store.calendars().map_err(words)?.is_empty() {
            store.add_calendar("Personal", Some("#C5A465")).map_err(words)?;
        }
        let mut books = Books { root: root.into(), store, books: Vec::new(), looked: 0 };
        books.refresh()?;
        Ok(books)
    }

    /// Reads the files again if any has changed. Says whether one had.
    pub fn refresh(&mut self) -> Outcome<bool> {
        let look = fingerprint(&self.root);
        if look == self.looked {
            return Ok(false);
        }
        let mut books = Vec::new();
        for calendar in self.store.calendars().map_err(words)? {
            let (entries, broken) = self.store.load(&calendar.id).map_err(words)?;
            let pages = entries
                .into_iter()
                .map(|entry| {
                    let (events, unread) = event::events(&entry.doc);
                    Page { reading: hash(entry.doc.text()), events, unread, entry }
                })
                .collect();
            let calendar = Calendar { id: calendar.id, name: calendar.name, colour: calendar.colour };
            books.push(Book { calendar, pages, broken });
        }
        self.books = books;
        self.looked = look;
        Ok(true)
    }

    pub fn calendars(&self) -> Vec<Calendar> {
        self.books.iter().map(|b| b.calendar.clone()).collect()
    }

    pub fn between(&self, from: NaiveDate, to: NaiveDate) -> Days {
        let here = clock::zone();
        let mut days = Days::default();
        for book in &self.books {
            let name = &book.calendar.name;
            days.problems.extend(book.broken.iter().map(|b| format!("{name}: {} can't be read: {}.", file_of(&b.path), b.why)));
            for page in &book.pages {
                let (found, odd) = repeat::among(&page.events, from, to, here);
                for u in page.unread.iter().chain(&odd) {
                    let title = if u.title.is_empty() { "an event" } else { &u.title };
                    days.problems.push(format!("{name}: “{title}” isn't shown in full: {}.", u.why));
                }
                days.events.extend(found.iter().map(|o| shown(book, page, o)));
            }
        }
        days.events.sort_by(|a, b| (a.start, !a.all_day, &a.title).cmp(&(b.start, !b.all_day, &b.title)));
        days
    }

    /// Events whose title, place or notes have `query` in them: each once,
    /// the next time it happens or else the last.
    pub fn search(&self, query: &str, today: NaiveDate) -> Vec<Event> {
        let here = clock::zone();
        let query = query.to_lowercase();
        let mut found = Vec::new();
        for book in &self.books {
            for page in &book.pages {
                for event in &page.events {
                    if ![&event.title, &event.place, &event.notes].iter().any(|t| t.to_lowercase().contains(&query)) {
                        continue;
                    }
                    let alone = std::slice::from_ref(event);
                    let start = event.start.here(here).date();
                    let next = repeat::among(alone, today, today + Duration::days(370), here).0.into_iter().find(|o| o.from.date() >= today || event.repeat.is_none());
                    let last = || repeat::among(alone, start, today.max(start + Duration::days(1)), here).0.pop();
                    found.extend(next.or_else(last).map(|o| shown(book, page, &o)));
                }
            }
        }
        found.sort_by_key(|e| e.start);
        found
    }

    pub fn details(&self, event: &Event) -> Outcome<Details> {
        let (page, occurrence) = self.find(event)?;
        let draft = Draft::of(&page.entry.doc, &occurrence).map_err(words)?;
        Ok(Details {
            calendar: event.calendar.clone(),
            title: draft.title,
            place: draft.place,
            notes: draft.notes,
            start: occurrence.from,
            end: occurrence.until,
            all_day: occurrence.start.is_day(),
            repeat: draft.repeat,
            reminders: draft.reminders,
        })
    }

    pub fn create(&mut self, details: &Details) -> Outcome<()> {
        let now = moment();
        let uid = edit::new_uid();
        let doc = edit::create(&uid, &fresh(details, now), now).map_err(words)?;
        self.store.add(&details.calendar, &uid, &doc).map_err(words)?;
        self.refresh().map(|_| ())
    }

    pub fn change(&mut self, event: &Event, details: &Details, scope: Scope) -> Outcome<()> {
        let now = moment();
        let (page, occurrence) = self.find(event)?;
        let was = Draft::of(&page.entry.doc, &occurrence).map_err(words)?;
        let draft = Draft { start: stamp(details.start, details.all_day, &was.start, now), end: stamp(details.end, details.all_day, &was.end, now), ..fresh(details, now) };
        let moving = details.calendar != event.calendar;
        if moving && event.repeats && scope != Scope::All {
            return Err("Only a whole series can move to another calendar.".into());
        }
        let change = edit::change(&page.entry.doc, &occurrence, &draft, scope_of(scope), now).map_err(words)?;
        if moving {
            // Another event in the same file would be left behind, or taken
            // along; either way not what was asked.
            let one = page.events.iter().all(|e| e.uid == occurrence.uid);
            let Change { doc: Some(doc), added: None } = &change else { return Err("That can't move to another calendar.".into()) };
            if !one {
                return Err("Its file holds other events too, so it can't move to another calendar.".into());
            }
            let added = self.store.add(&details.calendar, &occurrence.uid, doc).map_err(words)?;
            if let Err(why) = self.store.save(&event.calendar, &page.entry, &Change { doc: None, added: None }) {
                let _ = std::fs::remove_file(added.path);
                return Err(words(why));
            }
        } else {
            self.store.save(&event.calendar, &page.entry, &change).map_err(words)?;
        }
        self.refresh().map(|_| ())
    }

    pub fn delete(&mut self, event: &Event, scope: Scope) -> Outcome<()> {
        let (page, occurrence) = self.find(event)?;
        let change = edit::delete(&page.entry.doc, &occurrence, scope_of(scope), moment()).map_err(words)?;
        self.store.save(&event.calendar, &page.entry, &change).map_err(words)?;
        self.refresh().map(|_| ())
    }

    pub fn add_calendar(&mut self, name: &str, colour: &str) -> Outcome<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the calendar a name.".into());
        }
        let made = self.store.add_calendar(name, Some(colour)).map_err(words)?;
        self.refresh()?;
        Ok(made.id)
    }

    pub fn set_calendar(&mut self, id: &str, name: &str, colour: &str) -> Outcome<()> {
        if name.trim().is_empty() {
            return Err("Give the calendar a name.".into());
        }
        self.store.set_calendar(&store::Calendar { id: id.into(), name: name.trim().into(), colour: Some(colour.into()) }).map_err(words)?;
        self.refresh().map(|_| ())
    }

    pub fn import(&mut self, calendar: &str, text: &str) -> Outcome<Imported> {
        let done = self.store.import(calendar, text).map_err(words)?;
        for why in &done.failed {
            tracing::warn!("import: {why}");
        }
        self.refresh()?;
        Ok(Imported { added: done.added, already: done.already, left_out: done.left_out, failed: done.failed.len() })
    }

    pub fn export(&self, calendar: &str) -> Outcome<String> {
        let book = self.books.iter().find(|b| b.calendar.id == calendar).ok_or("That calendar is no longer there.")?;
        Ok(transfer::export(book.pages.iter().map(|p| &p.entry.doc)))
    }

    /// The reminders due after `from`, up to and including `to`.
    pub fn reminders(&self, from: chrono::DateTime<Utc>, to: chrono::DateTime<Utc>) -> Vec<Reminder> {
        let here = clock::zone();
        let mut found = Vec::new();
        for event in self.books.iter().flat_map(|b| &b.pages).filter(|p| p.events.iter().any(|e| !e.reminders.is_empty())) {
            let far = event.events.iter().flat_map(|e| &e.reminders).map(|m| m.abs()).max().unwrap_or(0).min(60 * 24 * 60);
            let wide = Duration::minutes(far) + Duration::days(2);
            let (first, last) = ((from - wide).date_naive(), (to + wide).date_naive());
            for o in repeat::among(&event.events, first, last, here).0 {
                for minutes in &o.reminders {
                    let due = o.start.instant(here) - Duration::minutes(*minutes);
                    if due > from && due <= to {
                        found.push(Reminder { due, title: o.title.clone(), place: o.place.clone(), start: o.from, all_day: o.start.is_day() });
                    }
                }
            }
        }
        found.sort_by_key(|r| r.due);
        found
    }

    fn find(&self, event: &Event) -> Outcome<(&Page, Occurrence)> {
        let gone = || "That event is no longer there.".to_string();
        let book = self.books.iter().find(|b| b.calendar.id == event.calendar).ok_or_else(gone)?;
        let page = book.pages.iter().find(|p| file_of(&p.entry.path) == event.file).ok_or_else(gone)?;
        if page.reading != event.reading {
            return Err("That event was just changed by something else. Have another look at it first.".into());
        }
        let day = event.start.date();
        let found = repeat::among(&page.events, day - Duration::days(1), day + Duration::days(2), clock::zone()).0;
        let one = found.into_iter().find(|o| o.part == event.part && o.from == event.start && o.start.is_day() == event.all_day).ok_or_else(gone)?;
        Ok((page, one))
    }
}

fn shown(book: &Book, page: &Page, o: &Occurrence) -> Event {
    Event {
        calendar: book.calendar.id.clone(),
        file: file_of(&page.entry.path),
        reading: page.reading.clone(),
        part: o.part,
        start: o.from,
        end: o.until,
        all_day: o.start.is_day(),
        repeats: o.key.is_some(),
        title: o.title.clone(),
        place: o.place.clone(),
    }
}

fn moment() -> Now {
    Now { at: Utc::now(), here: clock::zone() }
}

fn fresh(details: &Details, now: Now) -> Draft {
    let at = |when: NaiveDateTime| if details.all_day { Stamp::Day(when.date()) } else { Stamp::At(when, Zone::named(now.here)) };
    Draft {
        title: details.title.clone(),
        place: details.place.clone(),
        notes: details.notes.clone(),
        start: at(details.start),
        end: at(details.end),
        repeat: details.repeat.clone(),
        reminders: details.reminders.clone(),
    }
}

/// A time from the editor, which shows the clock here, in the form the event
/// had: an event kept in Berlin time stays in Berlin time.
fn stamp(when: NaiveDateTime, all_day: bool, was: &Stamp, now: Now) -> Stamp {
    if all_day == was.is_day() && when == was.here(now.here) {
        return was.clone();
    }
    match was {
        _ if all_day => Stamp::Day(when.date()),
        Stamp::At(_, zone) => {
            let at = Zone::named(now.here).instant(when, now.here);
            Stamp::At(zone.wall(at, now.here), zone.clone())
        }
        Stamp::Day(_) => Stamp::At(when, Zone::named(now.here)),
    }
}

fn scope_of(scope: Scope) -> edit::Scope {
    match scope {
        Scope::This => edit::Scope::This,
        Scope::Later => edit::Scope::Later,
        Scope::All => edit::Scope::All,
    }
}

fn words(error: reckoning_core::Error) -> String {
    use reckoning_core::Error as E;
    match error {
        E::Conflict => "That event was just changed by something else. Have another look at it first.".into(),
        E::Io(e) => format!("It couldn't be saved: {e}."),
        other => {
            let said = other.to_string();
            let mut chars = said.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>() + ".").unwrap_or_default()
        }
    }
}

fn file_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn hash(of: impl Hash) -> String {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// A number that changes when any file does.
fn fingerprint(root: &Path) -> u64 {
    let mut seen: HashMap<PathBuf, (u64, Option<std::time::SystemTime>)> = HashMap::new();
    let folders = std::fs::read_dir(root).into_iter().flatten().flatten().filter(|f| f.file_type().is_ok_and(|t| t.is_dir()));
    for folder in folders {
        seen.insert(folder.path(), (0, None));
        for file in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
            if file.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if let Ok(meta) = file.metadata() {
                seen.insert(file.path(), (meta.len(), meta.modified().ok()));
            }
        }
    }
    let mut seen: Vec<_> = seen.into_iter().collect();
    seen.sort();
    let mut hasher = DefaultHasher::new();
    seen.hash(&mut hasher);
    // Never what an unread one starts from.
    hasher.finish() | 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn books() -> (tempfile::TempDir, Books) {
        let dir = tempfile::tempdir().unwrap();
        let books = Books::open(dir.path()).unwrap();
        (dir, books)
    }

    fn tea(repeat: Option<&str>) -> Details {
        Details {
            calendar: "personal".into(),
            title: "Tea".into(),
            place: "Bag End".into(),
            notes: String::new(),
            start: at("2026-12-10 14:00"),
            end: at("2026-12-10 15:00"),
            all_day: false,
            repeat: repeat.map(Into::into),
            reminders: vec![10],
        }
    }

    fn days(books: &Books) -> Vec<Event> {
        books.between(at("2026-12-01 00:00").date(), at("2027-01-01 00:00").date()).events
    }

    #[test]
    fn events_are_kept_changed_and_deleted() {
        let (_dir, mut books) = books();
        books.create(&tea(Some("FREQ=DAILY;COUNT=4"))).unwrap();
        let shown = days(&books);
        assert_eq!(shown.len(), 4);
        let mut details = books.details(&shown[1]).unwrap();
        assert_eq!((details.start, details.end), (shown[1].start, shown[1].end));
        details.title = "Cake".into();
        books.change(&shown[1], &details, Scope::This).unwrap();
        // What was shown before the change is out of date.
        assert!(books.delete(&shown[2], Scope::All).unwrap_err().contains("something else"));
        let shown = days(&books);
        assert_eq!(shown.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Tea", "Cake", "Tea", "Tea"]);
        books.delete(&shown[2], Scope::Later).unwrap();
        assert_eq!(days(&books).len(), 2);
    }

    #[test]
    fn an_event_moves_to_another_calendar() {
        let (_dir, mut books) = books();
        books.create(&tea(None)).unwrap();
        let work = books.add_calendar("Work", "#7FA9C4").unwrap();
        let shown = days(&books);
        let mut details = books.details(&shown[0]).unwrap();
        details.calendar = work.clone();
        books.change(&shown[0], &details, Scope::All).unwrap();
        assert_eq!(days(&books).iter().map(|e| e.calendar.clone()).collect::<Vec<_>>(), [work]);
    }

    #[test]
    fn a_change_made_by_another_program_is_seen() {
        let (dir, mut books) = books();
        books.create(&tea(None)).unwrap();
        assert!(!books.refresh().unwrap());
        let file = dir.path().join("personal").join(&days(&books)[0].file);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("SUMMARY:Tea", "SUMMARY:Coffee")).unwrap();
        assert!(books.refresh().unwrap());
        assert_eq!(days(&books)[0].title, "Coffee");
        std::fs::write(dir.path().join("personal/bad.ics"), "nonsense").unwrap();
        books.refresh().unwrap();
        assert_eq!(books.between(at("2026-12-01 00:00").date(), at("2027-01-01 00:00").date()).problems.len(), 1);
    }

    #[test]
    fn a_zone_is_kept_when_the_time_changes() {
        let now = Now { at: Utc::now(), here: chrono_tz::Tz::America__New_York };
        let berlin = Stamp::At(at("2026-12-10 20:00"), Zone::named(chrono_tz::Tz::Europe__Berlin));
        assert_eq!(stamp(at("2026-12-10 14:00"), false, &berlin, now), berlin);
        assert_eq!(stamp(at("2026-12-10 15:00"), false, &berlin, now).value(), "20261210T210000");
    }

    #[test]
    fn reminders_come_due_once() {
        let (_dir, mut books) = books();
        books.create(&tea(Some("FREQ=DAILY"))).unwrap();
        let start = Zone::named(clock::zone()).instant(at("2026-12-12 14:00"), clock::zone());
        let due = start - Duration::minutes(10);
        assert_eq!(books.reminders(due - Duration::seconds(15), due).len(), 1);
        assert_eq!(books.reminders(due, due + Duration::seconds(15)).len(), 0);
    }

    #[test]
    fn search_finds_the_next_time() {
        let (_dir, mut books) = books();
        books.create(&tea(Some("FREQ=WEEKLY"))).unwrap();
        let found = |q: &str, day: &str| books.search(q, at(day).date()).into_iter().map(|e| e.start).collect::<Vec<_>>();
        assert_eq!(found("bag", "2026-12-12 00:00"), [at("2026-12-17 14:00")]);
        assert_eq!(found("TEA", "2026-01-01 00:00"), [at("2026-12-10 14:00")]);
        assert!(found("coffee", "2026-12-12 00:00").is_empty());
    }
}
