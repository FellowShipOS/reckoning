//! reckoningd: Reckoning's calendars, and its reminders.
//!
//! It is the only program that writes the calendars' files; Reckoning's
//! window asks it over the session bus, so the two never save over each
//! other. It starts with the session, or when something first asks for it.

mod books;
mod reminding;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use books::Books;
use chrono::{NaiveDate, Utc};
use futures_util::StreamExt;
use reckoning_common::{BUS, Details, Event, PATH, Scope, clock};
use reminding::{Note, Reminding};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::Value;
use zbus::{Connection, fdo, interface, proxy};

/// How often the files and the time are looked at. Short enough that a
/// reminder is on time, also after the computer wakes.
const LOOK: std::time::Duration = std::time::Duration::from_secs(10);

type Shared = Arc<Mutex<Books>>;

fn open(books: &Shared) -> MutexGuard<'_, Books> {
    // One call that went wrong doesn't end the service: the files on disk
    // are whole, and are read again when they differ.
    books.lock().unwrap_or_else(|e| e.into_inner())
}

struct Reckoning(Shared);

fn failed(why: impl ToString) -> fdo::Error {
    fdo::Error::Failed(why.to_string())
}

fn json(of: &impl Serialize) -> fdo::Result<String> {
    serde_json::to_string(of).map_err(failed)
}

fn read<T: DeserializeOwned>(text: &str) -> fdo::Result<T> {
    serde_json::from_str(text).map_err(failed)
}

impl Reckoning {
    /// The calendars as the files now are.
    fn fresh(&self) -> MutexGuard<'_, Books> {
        let mut books = open(&self.0);
        if let Err(why) = books.refresh() {
            tracing::warn!("{why}");
        }
        books
    }
}

/// Events and details go as JSON, the shapes in `reckoning-common`.
#[interface(name = "org.fellowship.Reckoning1")]
impl Reckoning {
    async fn calendars(&self) -> fdo::Result<String> {
        json(&self.fresh().calendars())
    }

    /// The events from one day up to but not including another, as
    /// 2026-12-31.
    async fn between(&self, from: &str, to: &str) -> fdo::Result<String> {
        let day = |s: &str| s.parse::<NaiveDate>().map_err(failed);
        let (from, to) = (day(from)?, day(to)?);
        if to < from || (to - from).num_days() > 400 {
            return Err(failed("that is too many days"));
        }
        json(&self.fresh().between(from, to))
    }

    async fn search(&self, query: &str) -> fdo::Result<String> {
        json(&self.fresh().search(query, clock::now().date()))
    }

    async fn details(&self, event: &str) -> fdo::Result<String> {
        let event: Event = read(event)?;
        json(&self.fresh().details(&event).map_err(failed)?)
    }

    async fn create(&self, details: &str, #[zbus(signal_emitter)] out: SignalEmitter<'_>) -> fdo::Result<()> {
        let details: Details = read(details)?;
        self.fresh().create(&details).map_err(failed)?;
        Ok(Self::changed(&out).await?)
    }

    async fn change(&self, event: &str, details: &str, scope: &str, #[zbus(signal_emitter)] out: SignalEmitter<'_>) -> fdo::Result<()> {
        let (event, details): (Event, Details) = (read(event)?, read(details)?);
        self.fresh().change(&event, &details, read::<Scope>(scope)?).map_err(failed)?;
        Ok(Self::changed(&out).await?)
    }

    async fn delete(&self, event: &str, scope: &str, #[zbus(signal_emitter)] out: SignalEmitter<'_>) -> fdo::Result<()> {
        let event: Event = read(event)?;
        self.fresh().delete(&event, read::<Scope>(scope)?).map_err(failed)?;
        Ok(Self::changed(&out).await?)
    }

    async fn add_calendar(&self, name: &str, colour: &str, #[zbus(signal_emitter)] out: SignalEmitter<'_>) -> fdo::Result<String> {
        let id = self.fresh().add_calendar(name, colour).map_err(failed)?;
        Self::changed(&out).await?;
        Ok(id)
    }

    async fn set_calendar(&self, id: &str, name: &str, colour: &str, #[zbus(signal_emitter)] out: SignalEmitter<'_>) -> fdo::Result<()> {
        self.fresh().set_calendar(id, name, colour).map_err(failed)?;
        Ok(Self::changed(&out).await?)
    }

    /// Add what a calendar file's text holds to a calendar.
    async fn import(&self, calendar: &str, text: &str, #[zbus(signal_emitter)] out: SignalEmitter<'_>) -> fdo::Result<String> {
        let done = self.fresh().import(calendar, text).map_err(failed)?;
        Self::changed(&out).await?;
        json(&done)
    }

    /// A calendar as one file's text.
    async fn export(&self, calendar: &str) -> fdo::Result<String> {
        self.fresh().export(calendar).map_err(failed)
    }

    /// Something changed: ask again.
    #[zbus(signal)]
    async fn changed(out: &SignalEmitter<'_>) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.Notifications", default_service = "org.freedesktop.Notifications", default_path = "/org/freedesktop/Notifications")]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(&self, app: &str, replaces: u32, icon: &str, title: &str, body: &str, actions: &[&str], hints: HashMap<&str, Value<'_>>, timeout: i32) -> zbus::Result<u32>;

    #[zbus(signal)]
    fn action_invoked(&self, id: u32, key: String) -> zbus::Result<()>;

    #[zbus(signal)]
    fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
}

async fn show(screen: &NotificationsProxy<'_>, note: &Note) -> zbus::Result<u32> {
    // A reminder stays until it's answered.
    let hints = HashMap::from([("desktop-entry", Value::from("org.fellowship.Reckoning")), ("urgency", Value::from(1u8)), ("resident", Value::from(true))]);
    let actions: &[&str] = if note.start.is_some() { &["default", "Open", "snooze", "Snooze 10 min", "dismiss", "Dismiss"] } else { &["default", "Open", "dismiss", "Dismiss"] };
    screen.notify("Reckoning", 0, "org.fellowship.Reckoning", &note.title, &note.body(clock::now(), clock::is_24_hour()), actions, hints, 0).await
}

/// Show reminders as they come due, and watch the files.
async fn remind(bus: Connection, books: Shared, file: PathBuf) -> zbus::Result<()> {
    let screen = NotificationsProxy::new(&bus).await?;
    let mut pressed = screen.receive_action_invoked().await?;
    let mut gone = screen.receive_notification_closed().await?;
    let out = SignalEmitter::new(&bus, PATH)?;
    let mut state = Reminding::load(&file);
    let mut look = tokio::time::interval(LOOK);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let mut keep = false;
        tokio::select! {
            _ = look.tick() => {
                let (changed, notes) = {
                    let mut books = open(&books);
                    let changed = books.refresh().unwrap_or_else(|why| { tracing::warn!("{why}"); false });
                    (changed, state.due(&books, Utc::now()))
                };
                if changed {
                    Reckoning::changed(&out).await?;
                }
                for note in notes {
                    match show(&screen, &note).await {
                        Ok(id) => state.showing(id, note),
                        Err(why) => tracing::warn!("a reminder couldn't be shown: {why}"),
                    }
                }
                keep = true;
            }
            // No more signals: the session is over, and so is this.
            signal = pressed.next() => if let Ok(args) = match signal { Some(s) => s, None => return Ok(()) }.args() {
                match args.key.as_str() {
                    "snooze" => keep = state.snooze(args.id, Utc::now()),
                    "default" => if let Some(note) = state.closed(args.id) {
                        keep = true;
                        let mut window = std::process::Command::new("reckoning");
                        if let Some(start) = note.start {
                            window.arg("--day").arg(start.date().to_string());
                        }
                        match window.spawn() {
                            // Waited for, so that it doesn't linger as a zombie.
                            Ok(mut child) => { std::thread::spawn(move || child.wait()); }
                            Err(why) => tracing::warn!("Reckoning couldn't be opened: {why}"),
                        }
                    },
                    _ => {}
                }
            },
            // Snooze is told before the closing that follows it.
            signal = gone.next() => if let Ok(args) = match signal { Some(s) => s, None => return Ok(()) }.args() {
                keep = state.closed(args.id).is_some();
            },
        }
        if keep && let Err(why) = state.save(&file) {
            tracing::warn!("what has been shown couldn't be kept: {why}");
        }
    }
}

fn folder(variable: &str, otherwise: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(otherwise))
        .join("reckoning")
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    let books: Shared = Arc::new(Mutex::new(Books::open(&folder("XDG_DATA_HOME", ".local/share").join("calendars"))?));
    let bus = zbus::connection::Builder::session()?.name(BUS)?.serve_at(PATH, Reckoning(books.clone()))?.build().await?;
    tokio::select! {
        ended = remind(bus.clone(), books, folder("XDG_STATE_HOME", ".local/state").join("reminders.json")) => ended?,
        _ = tokio::signal::ctrl_c() => {}
    }
    Ok(())
}
