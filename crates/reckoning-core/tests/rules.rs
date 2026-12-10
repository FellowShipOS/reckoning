//! A thousand repeat rules against dates worked out by other means.

use chrono::NaiveDate;
use chrono_tz::Tz;
use reckoning_core::repeat::between;
use reckoning_core::text::Document;

#[test]
fn repeats_fall_on_the_right_days() {
    let (from, to) = (NaiveDate::from_ymd_opt(1990, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2300, 1, 1).unwrap());
    let mut checked = 0;
    for line in include_str!("rules.tsv").lines().filter(|l| !l.starts_with('#')) {
        let [start, rule, dates] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let doc = Document::parse(&format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART:{start}\nRRULE:{rule}\nEND:VEVENT\nEND:VCALENDAR\n")).unwrap();
        let (found, unread) = between(&doc, from, to, Tz::UTC);
        assert!(unread.is_empty(), "{rule}: {unread:?}");
        let expected: Vec<&str> = dates.split(' ').collect();
        let got: Vec<String> = found.iter().take(expected.len()).map(|o| o.from.format("%Y%m%d").to_string()).collect();
        assert_eq!(got, expected, "{start} {rule}");
        // One that ends, ends there.
        if (rule.contains("COUNT") || rule.contains("UNTIL")) && expected.len() < 12 {
            assert_eq!(found.len(), expected.len(), "{start} {rule}");
        }
        checked += expected.len();
    }
    assert!(checked > 8_000, "only {checked} dates");
}
