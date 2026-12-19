use chrono::{Duration, NaiveDate};
use gripsou_core::repo::series::sample_days;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

#[test]
fn short_ranges_stay_daily() {
    let days = sample_days(d(2026, 8, 1), d(2026, 8, 10), 400);
    assert_eq!(days.len(), 10);
    assert_eq!(days.first(), Some(&d(2026, 8, 1)));
    assert_eq!(days.last(), Some(&d(2026, 8, 10)));
}

#[test]
fn long_ranges_are_capped_and_evenly_spaced() {
    let target: usize = 400;
    let from = d(2016, 1, 1);
    for span in [1i64, 399, 400, 401, 799, 800, 1300, 4000] {
        let days = sample_days(from, from + Duration::days(span), target);

        assert!(
            days.len() <= target + 1,
            "span {span}: got {} points",
            days.len()
        );
        assert_eq!(*days.first().unwrap(), from, "span {span}");

        let gaps: Vec<i64> = days.windows(2).map(|w| (w[1] - w[0]).num_days()).collect();
        let step = *gaps.last().unwrap();
        assert!(
            gaps[1..].iter().all(|&g| g == step) && gaps[0] <= step,
            "span {span}: uneven gaps {gaps:?}"
        );
    }
}

#[test]
fn the_last_point_is_always_the_end_date() {
    for span in [1i64, 7, 365, 4000] {
        let to = d(2026, 8, 24);
        let days = sample_days(to - Duration::days(span), to, 400);
        assert_eq!(days.last(), Some(&to), "span {span}");
    }
}

#[test]
fn days_are_ascending_and_unique() {
    let days = sample_days(d(2016, 1, 1), d(2026, 12, 31), 400);
    let mut sorted = days.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(days, sorted);
}

#[test]
fn never_returns_an_empty_axis() {
    let day = d(2026, 8, 24);
    assert_eq!(sample_days(day, day, 400), vec![day]);
    assert_eq!(sample_days(day + Duration::days(5), day, 400), vec![day]);
}
