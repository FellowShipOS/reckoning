//! Reckoning's calendar, without a window.
//!
//! Calendar files are kept as text ([`text::Document`]) and edited line by
//! line, so whatever Reckoning doesn't understand is written back exactly as
//! it was found.

pub mod edit;
pub mod event;
pub mod repeat;
pub mod store;
pub mod text;
pub mod time;
pub mod transfer;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a calendar file: {0}")]
    NotCalendar(String),
    #[error("that event is no longer there")]
    Missing,
    #[error("the end must be after the start")]
    EndBeforeStart,
    #[error("this event's repeat can't be moved to another day; change how it repeats instead")]
    CannotMove,
    #[error("this event's repeat isn't one Reckoning understands: {0}")]
    Repeat(String),
    #[error("several repeating events in this file share one id, so changing one could change another")]
    SharedId,
    #[error("the file was changed by something else")]
    Conflict,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
