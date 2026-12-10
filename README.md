# Reckoning

The calendar of FellowshipOS Desktop, named for the Shire Reckoning.

Month, week and day views, repeating events, reminders, and calendar files in
and out. It doesn't sync with
other calendars yet. FellowshipOS Desktop packages it from a tag.

Each calendar is a folder and each event an ordinary `.ics` file, under
`~/.local/share/reckoning/calendars`, so other programs can read them.
Anything in a file that Reckoning doesn't understand is kept as it was found.

## Running it from here

```sh
cargo build
target/debug/reckoningd &
target/debug/reckoning
```

`reckoningd` keeps the calendars and shows reminders; the window needs it
running. Needed to build: Rust (stable).

See [docs/design.md](docs/design.md) for how it works and
[AGENTS.md](AGENTS.md) for working on it.
