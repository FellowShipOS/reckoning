# Design

`reckoning-core` has no window and no Fellowship dependencies.

| Module | Job |
| --- | --- |
| `text` | A calendar file as lines, each kept as it was read. Edits replace only the lines they touch |
| `time` | Dates, times and zones, including the clock changes |
| `event` | What a file says about its events |
| `repeat` | When events happen: repeats, skipped and changed occurrences |
| `edit` | New, change, delete: this event, this and later, or all |
| `store` | Folders and files: atomic saves, and never over someone else's change |
| `transfer` | Import and export |

## Decisions

- **Files are edited as text.** Both calendar libraries tried lost or rewrote
  something on saving, so neither writes our files.
- **`rrule` works out repeats, on a clock with no zone;** the zone is applied
  to the results. An end date in UTC is first turned into the event's own zone.
  `calcard`'s own expansion ends such a series on the wrong day, so it is used
  only for time zone names and definitions.
- **A time the clocks skip moves on by what they skip; of a time they show
  twice, the first.**
- **An event of a day or longer keeps its wall-clock end across a clock
  change; a shorter one keeps its length.**
- **Saving fails if the file changed since it was read.** Splitting a series
  writes the new half first: a failure leaves an event twice, not missing.
- **Changing "all" carries only what was changed.** An occurrence edited
  before keeps its own title unless it still had the series'.
- **Moving a whole monthly or yearly series to another day is refused** when
  its rule names days ("the first Monday"): which day it becomes isn't ours to
  guess.

## Known limits

- Files must be UTF-8.
- Tasks and journals are left in files already here, but not imported.
- An import skips any event whose id is already in that calendar, even if it
  differs. Updating one is for sync.
- Old `EXRULE` and "this and future" changed occurrences are kept in the file
  but not followed.

## Tests

- `tests/samples.rs` runs over some 900 calendar files from many programs,
  which the `calcard` crate carries. They aren't copied here.
- `tests/rules.tsv` holds 1,017 repeat rules with dates from `python-dateutil`.
  All but 20 (week-number and year-day rules) were also checked day by day by
  a method that shares no code with it.
