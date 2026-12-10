//! Where calendars are kept: a folder for each, a file for each event (the
//! "vdir" layout other programs also use), with the calendar's name and
//! colour in files beside them.
//!
//!   calendars/home/displayname
//!   calendars/home/color
//!   calendars/home/3f0c….ics

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::edit::Change;
use crate::text::Document;
use crate::transfer::{self, LARGEST};
use crate::{Error, Result};

pub struct Store {
    root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    /// As `#RRGGBB`.
    pub colour: Option<String>,
}

/// An event's file as it was when read. Saving checks it still is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub doc: Document,
}

/// A file that couldn't be read. It's left alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub path: PathBuf,
    pub why: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Imported {
    pub added: usize,
    /// Already here, the same or not.
    pub already: usize,
    /// Tasks and the like.
    pub left_out: usize,
    pub failed: Vec<String>,
}

impl Store {
    /// Opens the folder, making it if need be. What's in a calendar is
    /// private, so only its owner can look.
    pub fn open(root: impl Into<PathBuf>) -> Result<Store> {
        let root = root.into();
        DirBuilder::new().recursive(true).mode(0o700).create(&root)?;
        Ok(Store { root })
    }

    pub fn calendars(&self) -> Result<Vec<Calendar>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let id = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type()?.is_dir() || id.starts_with('.') {
                continue;
            }
            let says = |file: &str| read(&entry.path().join(file)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            found.push(Calendar { name: says("displayname").unwrap_or_else(|| id.clone()), colour: says("color").filter(|c| is_colour(c)), id });
        }
        found.sort_by_key(|c: &Calendar| (c.name.to_lowercase(), c.id.clone()));
        Ok(found)
    }

    pub fn add_calendar(&self, name: &str, colour: Option<&str>) -> Result<Calendar> {
        let base: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let base = base.trim_matches('-');
        let base = if base.is_empty() { "calendar" } else { base };
        let mut id = base.to_string();
        for n in 2.. {
            match DirBuilder::new().mode(0o700).create(self.root.join(&id)) {
                Ok(()) => break,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => id = format!("{base}-{n}"),
                Err(e) => return Err(e.into()),
            }
        }
        let calendar = Calendar { id, name: name.trim().into(), colour: colour.map(Into::into) };
        self.set_calendar(&calendar)?;
        Ok(calendar)
    }

    /// Save a calendar's name and colour.
    pub fn set_calendar(&self, calendar: &Calendar) -> Result<()> {
        let folder = self.folder(&calendar.id)?;
        replace(&folder.join("displayname"), &calendar.name.replace(['\r', '\n'], " "))?;
        match calendar.colour.as_deref().filter(|c| is_colour(c)) {
            Some(colour) => replace(&folder.join("color"), colour),
            None => forget(&folder.join("color")),
        }
    }

    pub fn load(&self, calendar: &str) -> Result<(Vec<Entry>, Vec<Broken>)> {
        let (mut entries, mut broken) = (Vec::new(), Vec::new());
        for file in fs::read_dir(self.folder(calendar)?)? {
            let path = file?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with('.') || !name.ends_with(".ics") {
                continue;
            }
            match read(&path).and_then(|text| Document::parse(&text)) {
                Ok(doc) => entries.push(Entry { path, doc }),
                Err(why) => broken.push(Broken { path, why: why.to_string() }),
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        broken.sort_by(|a, b| a.path.cmp(&b.path));
        Ok((entries, broken))
    }

    /// Add a new event's file. One with that id already there is a conflict.
    pub fn add(&self, calendar: &str, uid: &str, doc: &Document) -> Result<Entry> {
        let path = self.folder(calendar)?.join(file_name(uid));
        let part = write_beside(&path, &doc.text())?;
        // A hard link, unlike a rename, won't replace what's there.
        let linked = fs::hard_link(&part, &path);
        let _ = fs::remove_file(&part);
        match linked {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(Error::Conflict),
            other => other?,
        }
        sync_folder(&path)?;
        Ok(Entry { path, doc: doc.clone() })
    }

    /// Save an edit, unless the file has changed since it was read.
    pub fn save(&self, calendar: &str, entry: &Entry, change: &Change) -> Result<()> {
        if entry.path.parent() != Some(self.folder(calendar)?.as_path()) {
            return Err(Error::Missing);
        }
        match read(&entry.path) {
            Ok(text) if text == entry.doc.text() => {}
            Ok(_) | Err(Error::NotCalendar(_)) => return Err(Error::Conflict),
            Err(Error::Io(e)) if e.kind() == ErrorKind::NotFound => return Err(Error::Missing),
            Err(e) => return Err(e),
        }
        // The new half of a split first: failing between the two leaves an
        // event twice rather than not at all.
        let added = change.added.as_ref().map(|(uid, doc)| self.add(calendar, uid, doc)).transpose()?;
        let saved = match &change.doc {
            Some(doc) => replace(&entry.path, &doc.text()),
            None => forget(&entry.path),
        };
        if saved.is_err()
            && let Some(added) = added
        {
            let _ = fs::remove_file(added.path);
        }
        saved
    }

    pub fn import(&self, calendar: &str, text: &str) -> Result<Imported> {
        let incoming = transfer::import(text)?;
        let mut done = Imported { left_out: incoming.left_out, ..Imported::default() };
        // Other programs name their files as they like, so it's the ids
        // inside that say what's here.
        let here: std::collections::HashSet<String> = self
            .load(calendar)?
            .0
            .iter()
            .flat_map(|e| e.doc.find("VEVENT").into_iter().filter_map(|p| e.doc.get(p, "UID")).map(|l| l.value.trim().to_string()).collect::<Vec<_>>())
            .collect();
        for (uid, doc) in incoming.events {
            if here.contains(&uid) {
                done.already += 1;
                continue;
            }
            match self.add(calendar, &uid, &doc) {
                Ok(_) => done.added += 1,
                Err(why) => done.failed.push(format!("{uid}: {why}")),
            }
        }
        Ok(done)
    }

    pub fn export(&self, calendar: &str) -> Result<String> {
        Ok(transfer::export(self.load(calendar)?.0.iter().map(|e| &e.doc)))
    }

    fn folder(&self, calendar: &str) -> Result<PathBuf> {
        if calendar.is_empty() || calendar.starts_with('.') || calendar.contains('/') {
            return Err(Error::Missing);
        }
        Ok(self.root.join(calendar))
    }
}

/// A file name for an event. An id can hold anything, a path included.
fn file_name(uid: &str) -> String {
    let plain = !uid.starts_with('.') && uid.len() <= 120 && uid.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b));
    if plain && !uid.is_empty() {
        format!("{uid}.ics")
    } else {
        format!("{}.ics", uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, uid.as_bytes()))
    }
}

fn is_colour(colour: &str) -> bool {
    colour.strip_prefix('#').is_some_and(|c| matches!(c.len(), 6 | 8) && c.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn read(path: &Path) -> Result<String> {
    // Not a link to somewhere else, nor a pipe that never ends.
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(Error::NotCalendar("it isn't an ordinary file".into()));
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(LARGEST as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LARGEST {
        return Err(Error::NotCalendar("it is too large".into()));
    }
    String::from_utf8(bytes).map_err(|_| Error::NotCalendar("it isn't UTF-8 text".into()))
}

/// A finished file next to `path`, ready to take its place.
fn write_beside(path: &Path, text: &str) -> Result<PathBuf> {
    let part = path.with_file_name(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let written = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&part);
        return Err(e.into());
    }
    Ok(part)
}

/// The whole new file or the whole old one, never part of either.
fn replace(path: &Path, text: &str) -> Result<()> {
    let part = write_beside(path, text)?;
    if let Err(e) = fs::rename(&part, path) {
        let _ = fs::remove_file(&part);
        return Err(e.into());
    }
    sync_folder(path)
}

fn forget(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => sync_folder(path),
    }
}

fn sync_folder(path: &Path) -> Result<()> {
    if let Some(folder) = path.parent() {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}
