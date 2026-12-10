//! The event editor.

use std::fmt;

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use fellowship_focus::{button, text_input};
use fellowship_theme::fonts::px;
use iced::widget::{column, container, pick_list, row, scrollable, space, text, text_editor, toggler};
use iced::{Alignment, Element, Length};
use reckoning_common::{Calendar, Details, Event, clock};

use crate::{Message, dates, style};

pub const TITLE: &str = "title";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Start,
    Finish,
}

#[derive(Debug, Clone)]
pub enum Edit {
    Title(String),
    Calendar(String),
    AllDay(bool),
    Pick(Option<End>),
    Turn(i32),
    Day(NaiveDate),
    Time(End, NaiveTime),
    Repeat(Option<String>),
    Reminders(Vec<i64>),
    Place(String),
    Notes(text_editor::Action),
}

pub struct Editor {
    /// None for a new event.
    pub event: Option<Event>,
    pub was: Details,
    pub now: Details,
    notes: text_editor::Content,
    /// Which date's month is open, and the month it shows.
    pub picking: Option<(End, NaiveDate)>,
    pub error: Option<String>,
    pub busy: bool,
}

impl Editor {
    pub fn new(calendar: String, start: NaiveDateTime) -> Editor {
        let details = Details {
            calendar,
            title: String::new(),
            place: String::new(),
            notes: String::new(),
            start,
            end: start + Duration::hours(1),
            all_day: false,
            repeat: None,
            reminders: vec![10],
        };
        Editor::of(None, details)
    }

    pub fn of(event: Option<Event>, details: Details) -> Editor {
        Editor { event, notes: text_editor::Content::with_text(&details.notes), was: details.clone(), now: details, picking: None, error: None, busy: false }
    }

    pub fn update(&mut self, edit: Edit) {
        let d = &mut self.now;
        self.error = None;
        match edit {
            Edit::Title(title) => d.title = title,
            Edit::Calendar(id) => d.calendar = id,
            Edit::AllDay(on) => {
                let (first, last) = last_day(d);
                d.all_day = on;
                if on {
                    d.start = first.and_time(NaiveTime::MIN);
                    d.end = dates::days(last, 1).and_time(NaiveTime::MIN);
                    d.reminders = Vec::new();
                } else {
                    d.start = first.and_hms_opt(9, 0, 0).expect("nine o'clock");
                    d.end = last.and_hms_opt(10, 0, 0).expect("ten o'clock");
                    d.reminders = vec![10];
                }
            }
            Edit::Pick(which) => {
                let (first, last) = last_day(d);
                self.picking = which.map(|w| (w, dates::first(if w == End::Start { first } else { last })));
            }
            Edit::Turn(by) => {
                if let Some((_, month)) = &mut self.picking {
                    *month = dates::months(*month, by);
                }
            }
            Edit::Day(day) => {
                let Some((which, _)) = self.picking.take() else { return };
                let (first, last) = last_day(d);
                match which {
                    End::Start => {
                        let by = day - first;
                        d.start += by;
                        d.end += by;
                    }
                    End::Finish => {
                        let long = d.end - d.start;
                        d.end += day - last;
                        // The start comes along rather than be left behind.
                        if d.end < d.start {
                            d.start = d.end - long;
                        }
                    }
                }
            }
            Edit::Time(End::Start, time) => {
                let long = d.end - d.start;
                d.start = d.start.date().and_time(time);
                d.end = d.start + long;
            }
            Edit::Time(End::Finish, time) => {
                d.end = d.end.date().and_time(time);
                // Past midnight.
                if d.end < d.start && d.end.date() == d.start.date() {
                    d.end += Duration::days(1);
                }
            }
            Edit::Repeat(rule) => d.repeat = rule,
            Edit::Reminders(minutes) => d.reminders = minutes,
            Edit::Place(place) => d.place = place,
            Edit::Notes(action) => {
                let edits = action.is_edit();
                self.notes.perform(action);
                // Untouched notes are never rewritten, not even their line
                // endings.
                if edits {
                    d.notes = self.notes.text().trim_end().to_string();
                }
            }
        }
    }

    /// What to save, or what's wrong with it.
    pub fn check(&self) -> Result<Details, String> {
        let d = &self.now;
        if d.title.trim().is_empty() {
            return Err("Give the event a title.".into());
        }
        if d.end < d.start || (d.all_day && d.end == d.start) {
            return Err("The end must be after the start.".into());
        }
        let trimmed = |now: &str, was: &str| if now == was { now.to_string() } else { now.trim().to_string() };
        Ok(Details { title: trimmed(&d.title, &self.was.title), place: trimmed(&d.place, &self.was.place), ..d.clone() })
    }

    pub fn view<'a>(&'a self, calendars: &[Calendar]) -> Element<'a, Message> {
        let d = &self.now;
        let full = clock::is_24_hour();
        let size = px(15.0);
        let label = |words: &'static str| text(words).size(size).style(style::muted).width(px(92.0));
        let line = |words: &'static str, what: Element<'a, Message>| row![label(words), what].spacing(12).align_y(Alignment::Center);
        let edit = Message::Edit;

        let title = text_input("What is it?", &d.title)
            .id(TITLE)
            .on_input(move |t| edit(Edit::Title(t)))
            .on_submit(Message::Save)
            .size(size)
            .padding([9, 12])
            .style(style::input);
        let choices: Vec<Choice<String>> = calendars.iter().map(|k| Choice(k.id.clone(), k.name.clone())).collect();
        let calendar = picker(choices, &d.calendar, move |id| edit(Edit::Calendar(id)), Length::Fill);

        let (first, last) = last_day(d);
        let date = |which: End, day: NaiveDate| {
            let open = self.picking.is_some_and(|(w, _)| w == which);
            button(text(day.format("%a, %b %-d, %Y").to_string()).size(size))
                .width(Length::FillPortion(3))
                .padding([9, 12])
                .style(style::field)
                .on_press(edit(Edit::Pick((!open).then_some(which))))
        };
        let time = |which: End, at: NaiveTime| {
            let mut times: Vec<NaiveTime> = (0..96).map(|n| NaiveTime::from_num_seconds_from_midnight_opt(n * 900, 0).expect("within a day")).collect();
            if !times.contains(&at) {
                times.push(at);
                times.sort();
            }
            let choices = times.into_iter().map(|t| Choice(t, clock::time(t, full))).collect();
            picker(choices, &at, move |t| edit(Edit::Time(which, t)), Length::FillPortion(2))
        };
        let ends = |which: End, day: NaiveDate, at: NaiveTime| -> Element<'a, Message> {
            let mut both = row![date(which, day)].spacing(8).width(Length::Fill);
            if !d.all_day {
                both = both.push(time(which, at));
            }
            both.into()
        };

        let mut repeats: Vec<Choice<Option<String>>> = REPEATS.iter().map(|(rule, words)| Choice(rule.map(Into::into), words.to_string())).collect();
        if let Some(kept) = &self.was.repeat
            && !repeats.iter().any(|r| r.0.as_ref() == Some(kept))
        {
            repeats.push(Choice(Some(kept.clone()), repeat_words(Some(kept))));
        }
        let mut reminders: Vec<Choice<Vec<i64>>> = if d.all_day { ALL_DAY_REMINDERS } else { REMINDERS }.iter().map(|(m, words)| Choice(m.to_vec(), words.to_string())).collect();
        if !reminders.iter().any(|r| r.0 == d.reminders) {
            reminders.push(Choice(d.reminders.clone(), reminder_words(&d.reminders, d.all_day)));
        }

        let place = text_input("Optional", &d.place).on_input(move |t| edit(Edit::Place(t))).on_submit(Message::Save).size(size).padding([9, 12]).style(style::input);
        let notes = text_editor(&self.notes).placeholder("Optional").on_action(move |a| edit(Edit::Notes(a))).size(size).padding([9, 12]).height(px(64.0)).style(style::notes);

        let heading = if self.event.is_some() { "Edit event" } else { "New event" };
        let mut form = column![
            text(heading).size(px(21.0)).font(style::strong(fellowship_theme::fonts::TITLE)),
            line("Title", title.into()),
        ]
        .spacing(10);
        if let Some(why) = &self.error {
            form = form.push(row![space().width(px(104.0)), text(why).size(px(14.0)).style(style::warn)]);
        }
        form = form
            .push(line("Calendar", calendar))
            .push(line("All day", toggler(d.all_day).on_toggle(move |on| edit(Edit::AllDay(on))).size(24).style(style::switch).into()))
            .push(line("Starts", ends(End::Start, first, d.start.time())))
            .push(line("Ends", ends(End::Finish, last, d.end.time())))
            .push(line("Repeats", picker(repeats, &d.repeat, move |r| edit(Edit::Repeat(r)), Length::Fill)))
            .push(line("Reminder", picker(reminders, &d.reminders, move |r| edit(Edit::Reminders(r)), Length::Fill)))
            .push(line("Where", place.into()))
            .push(line("Notes", notes.into()));
        let mut buttons = row![].spacing(10).align_y(Alignment::Center);
        if let Some(event) = &self.event {
            buttons = buttons.push(press("Delete", style::danger, (!self.busy).then(|| Message::AskDelete(event.clone()))));
        }
        buttons = buttons
            .push(space().width(Length::Fill))
            .push(press("Cancel", style::outline, Some(Message::Dismiss)))
            .push(press("Save", style::filled, (!self.busy).then_some(Message::Save)));
        // All of it can be reached in a low window, or with large text.
        container(scrollable(container(form.push(space().height(4)).push(buttons)).padding([22, 24])).direction(style::slim())).width(px(560.0)).style(style::card).into()
    }
}

pub fn press<'a>(words: &'a str, look: fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style, message: Option<Message>) -> Element<'a, Message> {
    button(text(words).size(px(15.0)).font(style::strong(fellowship_theme::fonts::interface()))).padding([8, 17]).style(look).radius(9.0).on_press_maybe(message).into()
}

/// The first and last day something is on, as the editor shows them.
fn last_day(d: &Details) -> (NaiveDate, NaiveDate) {
    let last = if d.all_day { dates::days(d.end.date(), -1) } else { d.end.date() };
    (d.start.date(), last.max(d.start.date()))
}

const REPEATS: [(Option<&str>, &str); 5] = [
    (None, "Does not repeat"),
    (Some("FREQ=DAILY"), "Every day"),
    (Some("FREQ=WEEKLY"), "Every week"),
    (Some("FREQ=MONTHLY"), "Every month"),
    (Some("FREQ=YEARLY"), "Every year"),
];

const REMINDERS: &[(&[i64], &str)] = &[
    (&[], "No reminder"),
    (&[0], "When it starts"),
    (&[10], "10 minutes before"),
    (&[30], "30 minutes before"),
    (&[60], "1 hour before"),
    (&[1440], "1 day before"),
];

/// All-day events start at midnight, when nobody wants reminding.
const ALL_DAY_REMINDERS: &[(&[i64], &str)] = &[(&[], "No reminder"), (&[-540], "That morning, at 9"), (&[900], "The morning before, at 9"), (&[10080 - 540], "A week before")];

pub fn repeat_words(rule: Option<&str>) -> String {
    if let Some((_, words)) = REPEATS.iter().find(|(r, _)| *r == rule) {
        return words.to_string();
    }
    let rule = rule.unwrap_or_default();
    let part = |key: &str| rule.split(';').find_map(|p| p.strip_prefix(key)?.strip_prefix('='));
    let every = part("INTERVAL").and_then(|n| n.parse::<u32>().ok()).unwrap_or(1);
    let unit = match part("FREQ").unwrap_or_default() {
        "DAILY" => "day",
        "WEEKLY" => "week",
        "MONTHLY" => "month",
        "YEARLY" => "year",
        _ => return "As it is now".into(),
    };
    let mut words = if every > 1 { format!("Every {every} {unit}s") } else { format!("Every {unit}") };
    if part("BYDAY").is_some() || part("BYMONTHDAY").is_some() || part("BYSETPOS").is_some() {
        words.push_str(", on certain days");
    }
    if let Some(count) = part("COUNT") {
        words.push_str(&format!(", {count} times"));
    } else if let Some(until) = part("UNTIL").and_then(|u| NaiveDate::parse_from_str(u.get(..8)?, "%Y%m%d").ok()) {
        words.push_str(&until.format(", until %b %-d, %Y").to_string());
    }
    words
}

pub fn reminder_words(minutes: &[i64], all_day: bool) -> String {
    let known = if all_day { ALL_DAY_REMINDERS } else { REMINDERS };
    if let Some((_, words)) = known.iter().find(|(m, _)| *m == minutes) {
        return words.to_string();
    }
    let one = |m: &i64| {
        let (n, side) = (m.abs(), if *m < 0 { "after" } else { "before" });
        let (n, unit) = match n {
            n if n > 0 && n % 10080 == 0 => (n / 10080, "week"),
            n if n > 0 && n % 1440 == 0 => (n / 1440, "day"),
            n if n > 0 && n % 60 == 0 => (n / 60, "hour"),
            n => (n, "minute"),
        };
        format!("{n} {unit}{} {side}", if n == 1 { "" } else { "s" })
    };
    minutes.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// The half hour a click at a place among the hours means.
pub fn half_hour(minutes: f32) -> NaiveTime {
    let half = ((minutes / 30.0) as u32).min(46);
    NaiveTime::from_num_seconds_from_midnight_opt(half * 1800, 0).expect("within a day")
}

/// The next whole hour, for a new event today.
pub fn next_hour(now: NaiveDateTime) -> NaiveTime {
    NaiveTime::from_hms_opt((now.hour() + 1).min(22), 0, 0).expect("an hour")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice<T>(pub T, pub String);

impl<T> fmt::Display for Choice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}

pub fn picker<'a, T: Clone + PartialEq + 'a>(choices: Vec<Choice<T>>, chosen: &T, on: impl Fn(T) -> Message + 'a, width: Length) -> Element<'a, Message> {
    let chosen = choices.iter().find(|k| k.0 == *chosen).cloned();
    pick_list(choices, chosen, move |k: Choice<T>| on(k.0))
        .width(width)
        .padding([9, 12])
        .text_size(px(15.0))
        .menu_height(px(260.0))
        .style(style::pick)
        .menu_style(style::menu)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn editor() -> Editor {
        let mut e = Editor::new("c".into(), at("2026-12-10 09:00"));
        e.update(Edit::Title("Tea".into()));
        e
    }

    fn ends(e: &Editor) -> (NaiveDateTime, NaiveDateTime) {
        (e.now.start, e.now.end)
    }

    #[test]
    fn the_end_follows_the_start() {
        let mut e = editor();
        e.update(Edit::Time(End::Start, NaiveTime::from_hms_opt(23, 30, 0).unwrap()));
        assert_eq!(ends(&e), (at("2026-12-10 23:30"), at("2026-12-11 00:30")));
        e.update(Edit::Pick(Some(End::Start)));
        e.update(Edit::Day("2026-12-24".parse().unwrap()));
        assert_eq!(ends(&e), (at("2026-12-24 23:30"), at("2026-12-25 00:30")));
        e.update(Edit::Pick(Some(End::Finish)));
        e.update(Edit::Day("2026-12-20".parse().unwrap()));
        assert!(e.check().is_ok(), "{:?}", ends(&e));
    }

    #[test]
    fn an_earlier_end_is_past_midnight() {
        let mut e = editor();
        e.update(Edit::Time(End::Finish, NaiveTime::from_hms_opt(1, 0, 0).unwrap()));
        assert_eq!(ends(&e).1, at("2026-12-11 01:00"));
    }

    #[test]
    fn all_day_and_back() {
        let mut e = editor();
        e.update(Edit::AllDay(true));
        assert_eq!(ends(&e), (at("2026-12-10 00:00"), at("2026-12-11 00:00")));
        assert_eq!(last_day(&e.now).1, "2026-12-10".parse().unwrap());
        e.update(Edit::Pick(Some(End::Finish)));
        e.update(Edit::Day("2026-12-12".parse().unwrap()));
        assert_eq!(ends(&e).1, at("2026-12-13 00:00"));
        e.update(Edit::AllDay(false));
        assert_eq!(ends(&e), (at("2026-12-10 09:00"), at("2026-12-12 10:00")));
    }

    #[test]
    fn a_title_is_needed() {
        let mut e = editor();
        e.update(Edit::Title("  ".into()));
        assert!(e.check().unwrap_err().contains("title"));
    }

    #[test]
    fn words() {
        assert_eq!(repeat_words(Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO;UNTIL=20261231T000000Z")), "Every 2 weeks, on certain days, until Dec 31, 2026");
        assert_eq!(repeat_words(Some("FREQ=HOURLY")), "As it is now");
        assert_eq!(reminder_words(&[15, 2880], false), "15 minutes before, 2 days before");
        assert_eq!(half_hour(1439.0).hour(), 23);
    }
}
