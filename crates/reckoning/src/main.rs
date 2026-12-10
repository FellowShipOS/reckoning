//! Reckoning: the calendar of FellowshipOS Desktop.
//!
//! `reckoning [--day 2026-12-31] [file.ics]` opens on a day, or offers to
//! import a file. The calendars themselves are reckoningd's to keep.

mod board;
mod bus;
mod dates;
mod editor;
mod style;
mod view;

use std::collections::HashSet;
use std::path::PathBuf;

use bus::{Outcome, Shown};
use chrono::{NaiveDate, NaiveDateTime, Weekday};
use editor::{Edit, Editor};
use iced::keyboard::{self, key::Named};
use iced::widget::{Id, operation};
use iced::{Font, Point, Subscription, Task, Theme};
use reckoning_common::{Calendar, Details, Event, Imported, Scope, clock};

pub const SEARCH: &str = "search";
pub const HOURS: &str = "hours";
pub const DIALOG: &str = "dialog";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Month,
    Week,
    Day,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded(u64, Outcome<Shown>),
    Changed,
    Tick,
    Show(View),
    Today,
    Step(i32),
    Go(NaiveDate),
    /// Go to a day's own page.
    Visit(NaiveDate),
    TurnSmall(i32),
    Toggle(String),
    Query(String),
    Found(String, Outcome<Vec<Event>>),
    Scrolled(f32),
    Open(Event, Point),
    Details(Event, Outcome<Details>),
    New(NaiveDateTime),
    NewHere,
    EditThis,
    Edit(Edit),
    Save,
    AskDelete(Event),
    Scoped(Scope),
    Done(Outcome<()>),
    AskCalendar(Option<Calendar>),
    CalendarName(String),
    CalendarColour(String),
    KeepCalendar,
    AskTransfer,
    TransferTo(String),
    PickFile,
    Picked(Option<(PathBuf, Outcome<String>)>),
    Import,
    Imported(Outcome<Imported>),
    Export,
    Exported(Outcome<Option<PathBuf>>),
    Problems,
    Dismiss,
    Retry,
    Focus(bool),
    Key(char),
    FindEvents,
    Nothing,
}

/// What waits on "this one, or all of them?"
pub enum Doing {
    Save(Box<Editor>, Details),
    Delete(Event),
}

pub enum Dialog {
    None,
    Info { event: Event, details: Option<Outcome<Details>>, at: Point },
    Editor(Box<Editor>),
    Scope(Doing),
    Delete(Event),
    Calendar { id: Option<String>, name: String, colour: String, error: Option<String> },
    Transfer { calendar: String, file: Option<(PathBuf, String)>, error: Option<String> },
    Words { title: String, lines: Vec<String> },
}

pub struct Reckoning {
    pub view: View,
    pub day: NaiveDate,
    /// The month the small one shows.
    pub small: NaiveDate,
    pub now: NaiveDateTime,
    pub start: Weekday,
    pub full: bool,
    pub calendars: Vec<Calendar>,
    pub hidden: HashSet<String>,
    pub events: Vec<Event>,
    pub dots: HashSet<NaiveDate>,
    small_events: Vec<Event>,
    pub problems: Vec<String>,
    pub query: String,
    pub found: Option<Vec<Event>>,
    pub error: Option<String>,
    pub loaded: bool,
    pub dialog: Dialog,
    pub scrolled: f32,
    /// The last load asked for: an answer to an earlier one is out of date.
    asked: u64,
}

fn boot() -> (Reckoning, Task<Message>) {
    let now = clock::now();
    let mut day = now.date();
    let mut view = View::Month;
    let mut file = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--day" {
            if let Some(chosen) = args.next().and_then(|d| d.to_str()?.parse().ok()) {
                (day, view) = (chosen, View::Day);
            }
        } else {
            file = Some(PathBuf::from(arg));
        }
    }
    let mut app = Reckoning {
        view,
        day,
        small: dates::first(day),
        now,
        start: clock::week_start(),
        full: clock::is_24_hour(),
        calendars: Vec::new(),
        hidden: kept::load("hidden"),
        events: Vec::new(),
        dots: HashSet::new(),
        small_events: Vec::new(),
        problems: Vec::new(),
        query: String::new(),
        found: None,
        error: None,
        loaded: false,
        dialog: Dialog::None,
        scrolled: 0.0,
        asked: 0,
    };
    let mut tasks = vec![app.load(), app.to_morning()];
    if let Some(path) = file {
        tasks.push(Task::perform(read_file(path), Message::Picked));
    }
    (app, Task::batch(tasks))
}

impl Reckoning {
    /// The days the page shows: from the first, up to but not including the
    /// second.
    pub fn span(&self) -> (NaiveDate, NaiveDate) {
        match self.view {
            View::Month => {
                let (from, weeks) = dates::page(self.day, self.start);
                (from, dates::days(from, weeks as i64 * 7))
            }
            View::Week => {
                let from = dates::week(self.day, self.start);
                (from, dates::days(from, 7))
            }
            View::Day => (self.day, dates::days(self.day, 1)),
        }
    }

    fn load(&mut self) -> Task<Message> {
        self.asked += 1;
        let asked = self.asked;
        let from = dates::week(self.small, self.start);
        Task::perform(bus::shown(self.span(), (from, dates::days(from, 42))), move |shown| Message::Loaded(asked, shown))
    }

    fn go(&mut self, day: NaiveDate) -> Task<Message> {
        self.day = day;
        self.small = dates::first(day);
        self.query.clear();
        self.found = None;
        if matches!(self.dialog, Dialog::Info { .. }) {
            self.dialog = Dialog::None;
        }
        self.load()
    }

    /// The hours start at seven, not midnight.
    fn to_morning(&self) -> Task<Message> {
        if self.view == View::Month {
            return Task::none();
        }
        operation::scroll_to(Id::new(HOURS), operation::AbsoluteOffset { x: None, y: Some(7.0 * view::hour() - 10.0) })
    }

    fn show(&mut self, view: View) -> Task<Message> {
        self.view = view;
        let day = self.day;
        Task::batch([self.go(day), self.to_morning()])
    }

    pub fn calendar(&self, id: &str) -> Option<&Calendar> {
        self.calendars.iter().find(|k| k.id == id)
    }

    /// The calendar a new event goes to.
    fn first_calendar(&self) -> Option<String> {
        let last = kept::load("last");
        let shown = || self.calendars.iter().filter(|k| !self.hidden.contains(&k.id));
        shown().find(|k| last.contains(&k.id)).or_else(|| shown().find(|k| k.id == "personal")).or_else(|| shown().next()).or(self.calendars.first()).map(|k| k.id.clone())
    }

    fn new_event(&mut self, start: NaiveDateTime) -> Task<Message> {
        let Some(calendar) = self.first_calendar() else { return Task::none() };
        self.dialog = Dialog::Editor(Box::new(Editor::new(calendar, start)));
        operation::focus(Id::new(editor::TITLE))
    }

    fn find_dots(&mut self) {
        self.dots.clear();
        for event in self.small_events.iter().filter(|e| !self.hidden.contains(&e.calendar)) {
            let (mut day, last) = dates::spans(event);
            let mut left = 400;
            while day <= last && left > 0 {
                self.dots.insert(day);
                day = dates::days(day, 1);
                left -= 1;
            }
        }
    }

    /// Send off what's been decided on.
    fn do_it(&mut self, doing: Doing, scope: Scope) -> Task<Message> {
        match doing {
            Doing::Save(mut editor, details) => {
                editor.busy = true;
                let event = editor.event.clone();
                self.dialog = Dialog::Editor(editor);
                match event {
                    Some(event) => Task::perform(bus::change(event, details, scope), Message::Done),
                    None => Task::perform(bus::create(details), Message::Done),
                }
            }
            Doing::Delete(event) => {
                self.dialog = Dialog::None;
                Task::perform(bus::delete(event, scope), Message::Done)
            }
        }
    }
}

fn update(app: &mut Reckoning, message: Message) -> Task<Message> {
    match message {
        Message::Loaded(asked, outcome) => {
            if asked != app.asked {
                return Task::none();
            }
            match outcome {
                Ok(shown) => {
                    app.loaded = true;
                    if app.error.as_deref() == Some(bus::AWAY) {
                        app.error = None;
                    }
                    app.calendars = shown.calendars;
                    app.events = shown.days.events;
                    app.problems = shown.days.problems;
                    app.small_events = shown.small;
                    app.find_dots();
                    // A file it was opened with, read before the calendars.
                    let first = app.first_calendar();
                    if let Dialog::Transfer { calendar, .. } = &mut app.dialog
                        && calendar.is_empty()
                    {
                        *calendar = first.unwrap_or_default();
                    }
                }
                Err(why) => app.error = Some(why),
            }
        }
        Message::Changed => {
            let again = search(app);
            return Task::batch([app.load(), again]);
        }
        Message::Tick => {
            fellowship_theme::reload();
            let today = app.now.date();
            app.now = clock::now();
            app.full = clock::is_24_hour();
            // At midnight, and on a journey.
            if app.now.date() != today {
                return app.load();
            }
        }
        Message::Show(view) => return app.show(view),
        Message::Today => {
            let today = app.now.date();
            return app.go(today);
        }
        Message::Step(by) => {
            let day = match app.view {
                View::Month => dates::months(dates::first(app.day), by),
                View::Week => dates::days(app.day, i64::from(by) * 7),
                View::Day => dates::days(app.day, by.into()),
            };
            let today = app.now.date();
            let day = if app.view == View::Month && dates::first(day) == dates::first(today) { today } else { day };
            return app.go(day);
        }
        Message::Go(day) => return app.go(day),
        Message::Visit(day) => {
            app.view = View::Day;
            return Task::batch([app.go(day), app.to_morning()]);
        }
        Message::TurnSmall(by) => {
            app.small = dates::months(app.small, by);
            return app.load();
        }
        Message::Toggle(id) => {
            if !app.hidden.remove(&id) {
                app.hidden.insert(id);
            }
            kept::save("hidden", &app.hidden);
            app.find_dots();
        }
        Message::Query(query) => {
            app.query = query;
            return search(app);
        }
        Message::Found(query, outcome) => {
            if query == app.query.trim() && !query.is_empty() {
                match outcome {
                    Ok(found) => app.found = Some(found),
                    Err(why) => app.error = Some(why),
                }
            }
        }
        Message::Scrolled(to) => app.scrolled = to,
        Message::Open(event, at) => {
            app.dialog = Dialog::Info { event: event.clone(), details: None, at };
            return Task::perform(bus::details(event.clone()), move |d| Message::Details(event.clone(), d));
        }
        Message::Details(which, outcome) => {
            if let Dialog::Info { event, details, .. } = &mut app.dialog
                && *event == which
            {
                *details = Some(outcome);
            }
        }
        Message::New(start) => return app.new_event(start),
        Message::NewHere => {
            let start = if app.day == app.now.date() { app.day.and_time(editor::next_hour(app.now)) } else { app.day.and_hms_opt(9, 0, 0).expect("nine o'clock") };
            return app.new_event(start);
        }
        Message::EditThis => {
            if let Dialog::Info { event, details: Some(Ok(details)), .. } = &app.dialog {
                app.dialog = Dialog::Editor(Box::new(Editor::of(Some(event.clone()), details.clone())));
                return operation::focus(Id::new(editor::TITLE));
            }
        }
        Message::Edit(edit) => {
            if let Dialog::Editor(editor) = &mut app.dialog {
                editor.update(edit);
            }
        }
        Message::Save => {
            let Dialog::Editor(editor) = &mut app.dialog else { return Task::none() };
            if editor.busy {
                return Task::none();
            }
            let details = match editor.check() {
                Ok(details) => details,
                Err(why) => {
                    editor.error = Some(why);
                    return Task::none();
                }
            };
            if editor.event.is_some() && details == editor.was {
                app.dialog = Dialog::None;
                return Task::none();
            }
            // Another calendar is for the whole series.
            let ask = editor.event.as_ref().is_some_and(|e| e.repeats) && details.calendar == editor.was.calendar;
            let Dialog::Editor(editor) = std::mem::replace(&mut app.dialog, Dialog::None) else { return Task::none() };
            let doing = Doing::Save(editor, details);
            if ask {
                app.dialog = Dialog::Scope(doing);
            } else {
                return app.do_it(doing, Scope::All);
            }
        }
        Message::AskDelete(event) => {
            app.dialog = if event.repeats { Dialog::Scope(Doing::Delete(event)) } else { Dialog::Delete(event) };
        }
        Message::Scoped(scope) => match std::mem::replace(&mut app.dialog, Dialog::None) {
            Dialog::Scope(doing) => return app.do_it(doing, scope),
            Dialog::Delete(event) => return app.do_it(Doing::Delete(event), Scope::All),
            other => app.dialog = other,
        },
        Message::Done(outcome) => match (outcome, &mut app.dialog) {
            (Ok(()), dialog) => {
                if let Dialog::Editor(editor) = dialog
                    && editor.busy
                {
                    // Where the new event can be seen.
                    let (day, calendar, new) = (editor.now.start.date(), editor.now.calendar.clone(), editor.event.is_none());
                    *dialog = Dialog::None;
                    if app.hidden.remove(&calendar) {
                        kept::save("hidden", &app.hidden);
                    }
                    if new {
                        kept::save("last", &HashSet::from([calendar]));
                        return app.go(day);
                    }
                } else if matches!(dialog, Dialog::Calendar { .. }) {
                    *dialog = Dialog::None;
                }
                let again = search(app);
                return Task::batch([app.load(), again]);
            }
            (Err(why), Dialog::Editor(editor)) if editor.busy => {
                editor.busy = false;
                editor.error = Some(why);
            }
            (Err(why), Dialog::Calendar { error, .. }) => *error = Some(why),
            (Err(why), _) => app.error = Some(why),
        },
        Message::AskCalendar(calendar) => {
            let unused = || style::PALETTE.iter().map(|p| p.0).find(|k| !app.calendars.iter().any(|b| b.colour.as_deref() == Some(k))).unwrap_or(style::PALETTE[0].0);
            app.dialog = match calendar {
                Some(k) => Dialog::Calendar { id: Some(k.id), name: k.name, colour: k.colour.unwrap_or_else(|| style::PALETTE[0].0.into()), error: None },
                None => Dialog::Calendar { id: None, name: String::new(), colour: unused().into(), error: None },
            };
            return operation::focus(Id::new(editor::TITLE));
        }
        Message::CalendarName(new) => {
            if let Dialog::Calendar { name, error, .. } = &mut app.dialog {
                (*name, *error) = (new, None);
            }
        }
        Message::CalendarColour(new) => {
            if let Dialog::Calendar { colour, .. } = &mut app.dialog {
                *colour = new;
            }
        }
        Message::KeepCalendar => {
            if let Dialog::Calendar { id, name, colour, .. } = &app.dialog {
                return Task::perform(bus::keep_calendar(id.clone(), name.clone(), colour.clone()), Message::Done);
            }
        }
        Message::AskTransfer => {
            if let Some(calendar) = app.first_calendar() {
                app.dialog = Dialog::Transfer { calendar, file: None, error: None };
            }
        }
        Message::TransferTo(id) => {
            if let Dialog::Transfer { calendar, .. } = &mut app.dialog {
                *calendar = id;
            }
        }
        Message::PickFile => return Task::perform(pick_file(), Message::Picked),
        Message::Picked(None) => {}
        Message::Picked(Some((path, outcome))) => {
            // Opened with a file, the calendars may not be here yet.
            let calendar = match &app.dialog {
                Dialog::Transfer { calendar, .. } => calendar.clone(),
                _ => app.first_calendar().unwrap_or_default(),
            };
            app.dialog = match outcome {
                Ok(text) => Dialog::Transfer { calendar, file: Some((path, text)), error: None },
                Err(why) => Dialog::Transfer { calendar, file: None, error: Some(why) },
            };
        }
        Message::Import => {
            let first = app.first_calendar();
            if let Dialog::Transfer { calendar, file: Some((_, text)), .. } = &mut app.dialog {
                if calendar.is_empty() {
                    *calendar = first.unwrap_or_default();
                }
                return Task::perform(bus::import(calendar.clone(), text.clone()), Message::Imported);
            }
        }
        Message::Imported(Ok(done)) => {
            app.dialog = Dialog::Words { title: "Import finished".into(), lines: imported_words(&done) };
            return app.load();
        }
        Message::Imported(Err(why)) | Message::Exported(Err(why)) => {
            if let Dialog::Transfer { error, .. } = &mut app.dialog {
                *error = Some(why);
            } else {
                app.error = Some(why);
            }
        }
        Message::Export => {
            if let Dialog::Transfer { calendar, .. } = &app.dialog {
                let name = app.calendar(calendar).map_or(calendar.clone(), |k| k.name.clone());
                return Task::perform(save_file(calendar.clone(), name), Message::Exported);
            }
        }
        Message::Exported(Ok(None)) => {}
        Message::Exported(Ok(Some(path))) => {
            app.dialog = Dialog::Words { title: "Export finished".into(), lines: vec![format!("Saved as {}.", path.display())] };
        }
        Message::Problems => app.dialog = Dialog::Words { title: "Not everything could be shown".into(), lines: app.problems.clone() },
        Message::Dismiss => {
            app.dialog = match std::mem::replace(&mut app.dialog, Dialog::None) {
                // Back to the editor, with what was typed.
                Dialog::Scope(Doing::Save(editor, _)) => Dialog::Editor(editor),
                Dialog::Editor(mut editor) if editor.picking.is_some() => {
                    editor.picking = None;
                    Dialog::Editor(editor)
                }
                Dialog::None => {
                    app.query.clear();
                    app.found = None;
                    Dialog::None
                }
                _ => Dialog::None,
            };
        }
        Message::Retry => {
            app.error = None;
            return app.load();
        }
        Message::Focus(forward) => {
            let inside = !matches!(app.dialog, Dialog::None);
            return match (inside, forward) {
                (true, true) => fellowship_focus::next_in(Id::new(DIALOG)),
                (true, false) => fellowship_focus::previous_in(Id::new(DIALOG)),
                (false, true) => fellowship_focus::next(),
                (false, false) => fellowship_focus::previous(),
            };
        }
        Message::Key(key) => {
            if !matches!(app.dialog, Dialog::None) {
                return Task::none();
            }
            return match key {
                'n' => update(app, Message::NewHere),
                't' => update(app, Message::Today),
                'm' => app.show(View::Month),
                'w' => app.show(View::Week),
                'd' => app.show(View::Day),
                '<' => update(app, Message::Step(-1)),
                '>' => update(app, Message::Step(1)),
                _ => Task::none(),
            };
        }
        Message::FindEvents => {
            if matches!(app.dialog, Dialog::None) {
                return operation::focus(Id::new(SEARCH));
            }
        }
        Message::Nothing => {}
    }
    Task::none()
}

fn search(app: &mut Reckoning) -> Task<Message> {
    let query = app.query.trim().to_string();
    if query.is_empty() {
        app.found = None;
        return Task::none();
    }
    Task::perform(bus::search(query.clone()), move |found| Message::Found(query.clone(), found))
}

fn imported_words(done: &Imported) -> Vec<String> {
    let count = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let mut lines = vec![count(done.added, "event added.", "events added.")];
    if done.already > 0 {
        lines.push(count(done.already, "event was already here.", "events were already here."));
    }
    if done.left_out > 0 {
        lines.push(count(done.left_out, "task or other item was left out.", "tasks and other items were left out."));
    }
    if done.failed > 0 {
        lines.push(count(done.failed, "event couldn't be saved.", "events couldn't be saved."));
    }
    lines
}

const LARGEST: u64 = 64 * 1024 * 1024;

async fn read_file(path: PathBuf) -> Option<(PathBuf, Outcome<String>)> {
    let read = async {
        if tokio::fs::metadata(&path).await.map_err(|e| format!("It can't be read: {e}."))?.len() > LARGEST {
            return Err("That file is too large to be a calendar.".to_string());
        }
        let bytes = tokio::fs::read(&path).await.map_err(|e| format!("It can't be read: {e}."))?;
        String::from_utf8(bytes).map_err(|_| "That isn't a calendar file.".to_string())
    };
    let text = read.await;
    Some((path, text))
}

async fn pick_file() -> Option<(PathBuf, Outcome<String>)> {
    let file = rfd::AsyncFileDialog::new().set_title("Import a calendar file").add_filter("Calendar files", &["ics", "ical", "ifb"]).pick_file().await?;
    read_file(file.path().into()).await
}

async fn save_file(calendar: String, name: String) -> Outcome<Option<PathBuf>> {
    let text = bus::export(calendar).await?;
    let name: String = name.chars().map(|k| if k == '/' { '-' } else { k }).collect();
    let Some(file) = rfd::AsyncFileDialog::new().set_title("Export a calendar").set_file_name(format!("{name}.ics")).save_file().await else {
        return Ok(None);
    };
    let path = file.path().to_path_buf();
    tokio::fs::write(&path, text).await.map_err(|e| format!("It couldn't be saved: {e}."))?;
    Ok(Some(path))
}

/// Which calendars are unticked, and which an event was last added to: ids,
/// one to a line.
mod kept {
    use std::collections::HashSet;
    use std::path::PathBuf;

    fn file(name: &str) -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        let config = config.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
        Some(config.join("reckoning").join(name))
    }

    pub fn load(name: &str) -> HashSet<String> {
        file(name).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines().map(Into::into).collect()
    }

    pub fn save(name: &str, ids: &HashSet<String>) {
        let Some(file) = file(name) else { return };
        let mut ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        ids.sort();
        let saved = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, ids.join("\n")));
        if let Err(why) = saved {
            tracing::warn!("{} couldn't be kept: {why}", file.display());
        }
    }
}

fn subscription(_: &Reckoning) -> Subscription<Message> {
    Subscription::batch([
        iced::time::every(std::time::Duration::from_secs(5)).map(|_| Message::Tick),
        Subscription::run(bus::changes).map(|()| Message::Changed),
        iced::event::listen_with(|event, status, _| {
            let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else { return None };
            let free = status == iced::event::Status::Ignored;
            let plain = !modifiers.control() && !modifiers.alt() && !modifiers.logo();
            match key.as_ref() {
                keyboard::Key::Named(Named::Escape) => Some(Message::Dismiss),
                keyboard::Key::Named(Named::Tab) if free && plain => Some(Message::Focus(!modifiers.shift())),
                keyboard::Key::Named(Named::PageUp) if free => Some(Message::Key('<')),
                keyboard::Key::Named(Named::PageDown) if free => Some(Message::Key('>')),
                keyboard::Key::Character("f") if modifiers.control() => Some(Message::FindEvents),
                keyboard::Key::Character(k) if free && plain => k.chars().next().map(|k| Message::Key(k.to_ascii_lowercase())),
                _ => None,
            }
        }),
    ])
}

fn theme(_: &Reckoning) -> Theme {
    style::theme()
}

fn main() -> iced::Result {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    let scale = fellowship_theme::fonts::scale().max(1.0);
    let mut window = iced::window::Settings {
        size: iced::Size::new((1320.0 * scale).min(1700.0), (680.0 * scale).min(1000.0)),
        min_size: Some(iced::Size::new(860.0, 560.0)),
        ..Default::default()
    };
    window.platform_specific.application_id = "org.fellowship.Reckoning".into();
    iced::application(boot, update, view::view)
        .title("Reckoning")
        .theme(theme)
        .default_font(Font::with_name(fellowship_theme::fonts::interface()))
        .subscription(subscription)
        .window(window)
        .run()
}
