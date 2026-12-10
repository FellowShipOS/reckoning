//! Days, weeks and months.

use chrono::{Datelike, Days, Duration, Months, NaiveDate, NaiveTime, Weekday};
use reckoning_common::{Event, clock};

pub fn first(day: NaiveDate) -> NaiveDate {
    day.with_day(1).expect("every month has a first")
}

pub fn months(day: NaiveDate, by: i32) -> NaiveDate {
    let by_months = Months::new(by.unsigned_abs());
    let moved = if by < 0 { day.checked_sub_months(by_months) } else { day.checked_add_months(by_months) };
    moved.unwrap_or(day)
}

pub fn days(day: NaiveDate, by: i64) -> NaiveDate {
    let n = Days::new(by.unsigned_abs());
    let moved = if by < 0 { day.checked_sub_days(n) } else { day.checked_add_days(n) };
    moved.unwrap_or(day)
}

/// The day the week `day` is in starts on.
pub fn week(day: NaiveDate, start: Weekday) -> NaiveDate {
    days(day, -i64::from(day.weekday().days_since(start)))
}

/// The first day a month's page shows, and how many weeks.
pub fn page(day: NaiveDate, start: Weekday) -> (NaiveDate, usize) {
    let from = week(first(day), start);
    let last = days(months(first(day), 1), -1);
    (from, ((last - from).num_days() / 7 + 1) as usize)
}

/// The first and last day an event is on.
pub fn spans(event: &Event) -> (NaiveDate, NaiveDate) {
    let first = event.start.date();
    // Midnight belongs to the day before it.
    let last = if event.end > event.start { (event.end - Duration::seconds(1)).date() } else { first };
    (first, last.max(first))
}

/// Shown with the all-day events rather than among the hours.
pub fn is_long(event: &Event) -> bool {
    event.all_day || event.end - event.start >= Duration::days(1)
}

/// The part of an event that falls on a day, in minutes from midnight.
pub fn minutes(event: &Event, day: NaiveDate) -> Option<(f32, f32)> {
    let midnight = day.and_time(NaiveTime::MIN);
    let at = |t: chrono::NaiveDateTime| ((t - midnight).num_seconds() as f32 / 60.0).clamp(0.0, 1440.0);
    let (first, last) = spans(event);
    (first <= day && day <= last).then(|| (at(event.start), at(event.end)))
}

/// Side by side: for each stretch (start, end), which lane it's in and how
/// many lanes there are where it is. They must be in order of their start.
pub fn lanes(stretches: &[(f32, f32)]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let (mut group, mut group_end): (usize, f32) = (0, f32::MIN);
    let mut ends: Vec<f32> = Vec::new();
    for (n, &(start, end)) in stretches.iter().enumerate() {
        if start >= group_end {
            for lane in &mut out[group..n] {
                lane.1 = ends.len();
            }
            (group, group_end) = (n, f32::MIN);
            ends.clear();
        }
        let lane = ends.iter().position(|e| *e <= start).unwrap_or_else(|| {
            ends.push(0.0);
            ends.len() - 1
        });
        ends[lane] = end;
        group_end = group_end.max(end);
        out.push((lane, 1));
    }
    for lane in &mut out[group..] {
        lane.1 = ends.len();
    }
    out
}

/// Rows for bars across days: for each (first column, last column), the
/// highest row free all along it.
pub fn rows(bars: &[(usize, usize)], columns: usize) -> Vec<usize> {
    let mut used: Vec<Vec<usize>> = vec![Vec::new(); columns];
    bars.iter()
        .map(|&(a, b)| {
            let row = (0..).find(|r| used[a..=b].iter().all(|u| !u.contains(r))).expect("rows don't run out");
            used[a..=b].iter_mut().for_each(|u| u.push(row));
            row
        })
        .collect()
}

pub fn when(event: &Event, full: bool) -> String {
    let long = |d: NaiveDate| d.format("%A, %B %-d").to_string();
    let short = |d: NaiveDate| d.format("%a, %b %-d").to_string();
    let time = |t: chrono::NaiveDateTime| clock::time(t.time(), full);
    let (first, last) = spans(event);
    match (event.all_day, first == last) {
        (true, true) => long(first),
        (true, false) => format!("{} – {}", short(first), short(last)),
        (false, _) if event.end <= event.start => format!("{}, {}", long(first), time(event.start)),
        (false, true) => format!("{}, {} – {}", long(first), time(event.start), time(event.end)),
        (false, false) => format!("{}, {} – {}, {}", short(first), time(event.start), short(event.end.date()), time(event.end)),
    }
}

/// "9:30a", for where there's little room.
pub fn brief(at: NaiveTime, full: bool) -> String {
    clock::time(at, full).replace(" AM", "a").replace(" PM", "p")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn event(start: &str, end: &str, all_day: bool) -> Event {
        let at = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        Event { calendar: "c".into(), file: String::new(), reading: String::new(), part: 0, start: at(start), end: at(end), all_day, repeats: false, title: String::new(), place: String::new() }
    }

    #[test]
    fn pages() {
        assert_eq!(page(day("2026-12-10"), Weekday::Sun), (day("2026-11-29"), 5));
        assert_eq!(page(day("2026-12-10"), Weekday::Mon), (day("2026-11-30"), 5));
        assert_eq!(page(day("2027-02-01"), Weekday::Mon), (day("2027-02-01"), 4));
        assert_eq!(page(day("2026-08-01"), Weekday::Sun).1, 6);
        assert_eq!(months(day("2026-01-31"), 1), day("2026-02-28"));
    }

    #[test]
    fn events_end_the_day_before_midnight() {
        assert_eq!(spans(&event("2026-12-23 00:00", "2026-12-28 00:00", true)), (day("2026-12-23"), day("2026-12-27")));
        assert_eq!(spans(&event("2026-12-10 09:00", "2026-12-10 09:00", false)), (day("2026-12-10"), day("2026-12-10")));
        let night = event("2026-12-10 22:00", "2026-12-11 02:00", false);
        assert_eq!([minutes(&night, day("2026-12-10")), minutes(&night, day("2026-12-11")), minutes(&night, day("2026-12-12"))], [Some((1320.0, 1440.0)), Some((0.0, 120.0)), None]);
    }

    #[test]
    fn overlapping_events_share_the_width() {
        assert_eq!(lanes(&[(0.0, 10.0), (5.0, 15.0), (10.0, 20.0), (20.0, 30.0)]), [(0, 2), (1, 2), (0, 2), (0, 1)]);
        assert_eq!(lanes(&[(0.0, 100.0), (10.0, 20.0), (30.0, 40.0)]), [(0, 2), (1, 2), (1, 2)]);
        assert!(lanes(&[]).is_empty());
    }

    #[test]
    fn bars_take_the_first_free_row() {
        assert_eq!(rows(&[(0, 6), (2, 4), (0, 1), (3, 3)], 7), [0, 1, 1, 2]);
    }

    #[test]
    fn words() {
        assert_eq!(when(&event("2026-12-10 09:00", "2026-12-10 10:30", false), false), "Thursday, December 10, 9 AM – 10:30 AM");
        assert_eq!(when(&event("2026-12-23 00:00", "2026-12-28 00:00", true), false), "Wed, Dec 23 – Sun, Dec 27");
        assert_eq!(when(&event("2026-12-10 22:00", "2026-12-11 02:00", false), true), "Thu, Dec 10, 22:00 – Fri, Dec 11, 02:00");
    }
}
