# Reckoning

The calendar of FellowshipOS Desktop, named for the Shire Reckoning.

**Early days:** the core is built and tested. There is no window yet.

Each calendar is a folder and each event an ordinary `.ics` file, so other
programs can read them. Anything in a file that Reckoning doesn't understand
is written back exactly as it was found.

## Building

```sh
cargo test
```

Needed: Rust (stable). See [docs/design.md](docs/design.md) for how it works
and [AGENTS.md](AGENTS.md) for working on it.
