//! Asking the service.

use iced::futures::channel::mpsc::Sender;
use iced::futures::{SinkExt, Stream, StreamExt};
use reckoning_common::{Calendar, Days, Details, Event, Imported, Scope};
use serde::de::DeserializeOwned;
use zbus::proxy;

use chrono::NaiveDate;

#[proxy(interface = "org.fellowship.Reckoning1", default_service = "org.fellowship.Reckoning1", default_path = "/org/fellowship/Reckoning1")]
trait Reckoning {
    fn calendars(&self) -> zbus::Result<String>;
    fn between(&self, from: &str, to: &str) -> zbus::Result<String>;
    fn search(&self, query: &str) -> zbus::Result<String>;
    fn details(&self, event: &str) -> zbus::Result<String>;
    fn create(&self, details: &str) -> zbus::Result<()>;
    fn change(&self, event: &str, details: &str, scope: &str) -> zbus::Result<()>;
    fn delete(&self, event: &str, scope: &str) -> zbus::Result<()>;
    fn add_calendar(&self, name: &str, colour: &str) -> zbus::Result<String>;
    fn set_calendar(&self, id: &str, name: &str, colour: &str) -> zbus::Result<()>;
    fn import(&self, calendar: &str, text: &str) -> zbus::Result<String>;
    fn export(&self, calendar: &str) -> zbus::Result<String>;

    #[zbus(signal)]
    fn changed(&self) -> zbus::Result<()>;
}

pub type Outcome<T> = Result<T, String>;

pub const AWAY: &str = "The calendar service isn't running, so nothing can be shown or saved.";

async fn service() -> Outcome<ReckoningProxy<'static>> {
    // One connection for as long as the window is open.
    static BUS: std::sync::OnceLock<zbus::Connection> = std::sync::OnceLock::new();
    let bus = match BUS.get() {
        Some(bus) => bus.clone(),
        None => {
            let made = zbus::Connection::session().await.map_err(words)?;
            BUS.get_or_init(|| made).clone()
        }
    };
    ReckoningProxy::new(&bus).await.map_err(words)
}

fn words(error: zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(name, Some(said), _) if name.as_str() == "org.freedesktop.DBus.Error.Failed" => said,
        other => {
            tracing::warn!("{other}");
            AWAY.into()
        }
    }
}

fn read<T: DeserializeOwned>(text: &str) -> Outcome<T> {
    serde_json::from_str(text).map_err(|why| {
        tracing::warn!("{why}");
        "The calendar service is a different version. Signing out and in again should help.".into()
    })
}

fn json(of: &impl serde::Serialize) -> String {
    serde_json::to_string(of).expect("plain data")
}

/// The calendars, and what happens on the days asked for: those of the
/// page, and those of the small month.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    pub calendars: Vec<Calendar>,
    pub days: Days,
    pub small: Vec<Event>,
}

pub async fn shown(page: (NaiveDate, NaiveDate), small: (NaiveDate, NaiveDate)) -> Outcome<Shown> {
    let service = service().await?;
    let calendars = read(&service.calendars().await.map_err(words)?)?;
    let days: Days = read(&service.between(&page.0.to_string(), &page.1.to_string()).await.map_err(words)?)?;
    let small: Days = read(&service.between(&small.0.to_string(), &small.1.to_string()).await.map_err(words)?)?;
    Ok(Shown { calendars, days, small: small.events })
}

pub async fn search(query: String) -> Outcome<Vec<Event>> {
    read(&service().await?.search(&query).await.map_err(words)?)
}

pub async fn details(event: Event) -> Outcome<Details> {
    read(&service().await?.details(&json(&event)).await.map_err(words)?)
}

pub async fn create(details: Details) -> Outcome<()> {
    service().await?.create(&json(&details)).await.map_err(words)
}

pub async fn change(event: Event, details: Details, scope: Scope) -> Outcome<()> {
    service().await?.change(&json(&event), &json(&details), &json(&scope)).await.map_err(words)
}

pub async fn delete(event: Event, scope: Scope) -> Outcome<()> {
    service().await?.delete(&json(&event), &json(&scope)).await.map_err(words)
}

/// A new calendar when `id` is None.
pub async fn keep_calendar(id: Option<String>, name: String, colour: String) -> Outcome<()> {
    let service = service().await?;
    match id {
        Some(id) => service.set_calendar(&id, &name, &colour).await.map_err(words),
        None => service.add_calendar(&name, &colour).await.map(|_| ()).map_err(words),
    }
}

pub async fn import(calendar: String, text: String) -> Outcome<Imported> {
    read(&service().await?.import(&calendar, &text).await.map_err(words)?)
}

pub async fn export(calendar: String) -> Outcome<String> {
    service().await?.export(&calendar).await.map_err(words)
}

/// One `()` whenever the calendars change, for as long as the window is
/// open.
pub fn changes() -> impl Stream<Item = ()> {
    iced::stream::channel(4, async |mut out: Sender<()>| {
        loop {
            if let Ok(service) = service().await
                && let Ok(mut changed) = service.receive_changed().await
            {
                while changed.next().await.is_some() {
                    let _ = out.send(()).await;
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    })
}
