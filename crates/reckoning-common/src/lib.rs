//! What Reckoning's service and its window say to each other, as JSON over
//! the session bus, and how both write dates.

pub mod clock;

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

pub const BUS: &str = "org.fellowship.Reckoning1";
pub const PATH: &str = "/org/fellowship/Reckoning1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    /// `#RRGGBB`
    pub colour: Option<String>,
}

/// One time an event happens, on a clock here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub calendar: String,
    /// The file it's in, and what that file said when it was read: an edit
    /// made from an older reading is refused.
    pub file: String,
    pub reading: String,
    pub part: usize,
    pub start: NaiveDateTime,
    /// When it's over; for an all-day event, midnight after its last day.
    pub end: NaiveDateTime,
    pub all_day: bool,
    pub repeats: bool,
    pub title: String,
    pub place: String,
}

/// An event's details, as the editor has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub calendar: String,
    pub title: String,
    pub place: String,
    pub notes: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
    /// An iCalendar rule, such as FREQ=WEEKLY.
    pub repeat: Option<String>,
    /// Minutes before the start.
    pub reminders: Vec<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    This,
    Later,
    All,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Days {
    pub events: Vec<Event>,
    /// What couldn't be read, in words.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub added: usize,
    pub already: usize,
    pub left_out: usize,
    pub failed: usize,
}
