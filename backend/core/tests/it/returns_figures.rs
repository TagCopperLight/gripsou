use chrono::NaiveDate;
use gripsou_core::returns::{CashFlow, Flow, Missing, Position, returns, scope_return, xirr};
use rust_decimal::Decimal;
use uuid::Uuid;

fn d(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn f(day: &str, amount: f64) -> Flow {
    Flow {
        day: d(day),
        amount,
    }
}

fn dec(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn pos(holding: u128, account: u128, complete: bool, value: &str) -> Position {
    Position {
        holding_id: Uuid::from_u128(holding),
        account_id: Uuid::from_u128(account),
        name: format!("H{holding}"),
        complete,
        value: dec(value),
        fx_missing: false,
    }
}

fn lot(holding: u128, account: u128, day: &str, amount: &str) -> CashFlow {
    CashFlow {
        holding_id: Some(Uuid::from_u128(holding)),
        account_id: Uuid::from_u128(account),
        day: d(day),
        amount: Some(dec(amount)),
        buy: amount.starts_with('-'),
    }
}

fn dividend(account: u128, day: &str, amount: &str) -> CashFlow {
    CashFlow {
        holding_id: None,
        buy: false,
        ..lot(0, account, day, amount)
    }
}

fn all<T>(v: &[T]) -> Vec<&T> {
    v.iter().collect()
}

#[test]
fn complete_position_gives_its_return() {
    let p = [pos(1, 10, true, "1100")];
    let fl = [lot(1, 10, "2025-01-01", "-1000")];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
    assert_eq!(s.since, Some(d("2025-01-01")));
    assert_eq!((s.invested, s.value), (Some(dec("1000")), dec("1100")));
    assert!(s.missing.is_empty());
}

#[test]
fn incomplete_position_is_left_out_of_every_figure() {
    let p = [pos(1, 10, true, "1100"), pos(2, 10, false, "500")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        lot(2, 10, "2025-06-01", "-100"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
    assert_eq!((s.invested, s.value), (Some(dec("1000")), dec("1100")));
    assert_eq!(
        s.missing,
        vec![Missing {
            holding_id: Uuid::from_u128(2),
            name: "H2".into()
        }]
    );
}

#[test]
fn dividends_count_at_account_level() {
    let p = [pos(1, 10, true, "1050")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        dividend(10, "2026-01-01", "50"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
}

#[test]
fn dividends_of_an_account_with_nothing_complete_are_ignored() {
    let p = [pos(1, 10, true, "1100"), pos(2, 20, false, "500")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        dividend(20, "2025-06-01", "999"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
}

#[test]
fn dividends_of_a_partly_recorded_account_are_ignored() {
    let p = [pos(1, 10, true, "1100"), pos(2, 10, false, "500")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        dividend(10, "2025-06-01", "999"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
}

#[test]
fn dividends_before_the_first_lot_are_ignored() {
    let p = [pos(1, 10, true, "1100")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        dividend(10, "2024-06-01", "999"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
}

#[test]
fn an_unvalued_position_is_left_out_of_every_figure() {
    let mut p = [pos(1, 10, true, "1100"), pos(2, 10, true, "0")];
    p[1].fx_missing = true;
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        lot(2, 10, "2024-01-01", "-700"),
        dividend(10, "2025-06-01", "999"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
    assert_eq!(s.since, Some(d("2025-01-01")));
    assert_eq!((s.invested, s.value), (Some(dec("1000")), dec("1100")));
    assert_eq!(s.unvalued.len(), 1);
    assert!(s.missing.is_empty());
}

#[test]
fn a_missing_rate_leaves_the_return_unknown() {
    let p = [pos(1, 10, true, "1100")];
    let mut fl = [lot(1, 10, "2025-01-01", "-1000")];
    fl[0].amount = None;
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert_eq!(s.annualised, None);
    assert_eq!(s.since, Some(d("2025-01-01")));
}

#[test]
fn nothing_complete_means_no_return() {
    let p = [pos(1, 10, false, "500")];
    let fl = [lot(1, 10, "2025-01-01", "-500")];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert_eq!((s.annualised, s.since), (None, None));
}

#[test]
fn sold_out_position_contributes_its_flows() {
    let p = [pos(1, 10, true, "0")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        lot(1, 10, "2026-01-01", "1100"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert!((s.annualised.unwrap() - 0.10).abs() < 1e-6);
    assert_eq!(
        (s.invested, s.received, s.value),
        (Some(dec("1000")), Some(dec("1100")), dec("0"))
    );
}

#[test]
fn a_partial_sale_counts_in_what_was_invested_and_received() {
    let p = [pos(1, 10, true, "450")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        lot(1, 10, "2025-07-01", "750"),
        dividend(10, "2025-09-01", "20"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert_eq!(
        (s.invested, s.received, s.value),
        (Some(dec("1000")), Some(dec("770")), dec("450"))
    );
    assert!(s.annualised.unwrap() > 0.0);
}

#[test]
fn left_out_flows_are_neither_invested_nor_received() {
    let p = [pos(1, 10, true, "1100"), pos(2, 20, false, "500")];
    let fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        lot(2, 20, "2025-01-01", "-400"),
        dividend(20, "2025-06-01", "30"),
    ];
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert_eq!(
        (s.invested, s.received),
        (Some(dec("1000")), Some(dec("0")))
    );
}

#[test]
fn a_missing_rate_leaves_only_its_side_unknown() {
    let p = [pos(1, 10, true, "450")];
    let mut fl = [
        lot(1, 10, "2025-01-01", "-1000"),
        lot(1, 10, "2025-07-01", "750"),
    ];
    fl[1].amount = None;
    let s = scope_return(&all(&p), &all(&fl), d("2026-01-01"));
    assert_eq!((s.invested, s.received), (Some(dec("1000")), None));
}

#[test]
fn returns_splits_by_account_largest_first() {
    let p = [pos(1, 10, true, "100"), pos(2, 20, true, "1100")];
    let fl = [
        lot(1, 10, "2025-01-01", "-90"),
        lot(2, 20, "2025-01-01", "-1000"),
    ];
    let r = returns(&p, &fl, d("2026-01-01"));
    let ids: Vec<_> = r.accounts.iter().map(|a| a.account_id).collect();
    assert_eq!(ids, vec![Uuid::from_u128(20), Uuid::from_u128(10)]);
    assert_eq!(r.total.value, dec("1200"));
    assert!(r.total.annualised.is_some());
}

#[test]
fn one_year_ten_percent() {
    let r = xirr(&[f("2025-01-01", -1000.0), f("2026-01-01", 1100.0)]).unwrap();
    assert!((r - 0.10).abs() < 1e-6, "{r}");
}

#[test]
fn two_deposits_compound() {
    let r = xirr(&[
        f("2024-01-01", -1000.0),
        f("2024-12-31", -1000.0),
        f("2025-12-31", 2310.0),
    ])
    .unwrap();
    assert!((r - 0.10).abs() < 1e-3, "{r}");
}

#[test]
fn a_loss_is_negative() {
    let r = xirr(&[f("2025-01-01", -1000.0), f("2026-01-01", 900.0)]).unwrap();
    assert!((r + 0.10).abs() < 1e-6, "{r}");
}

#[test]
fn short_periods_are_annualised() {
    let r = xirr(&[f("2026-01-01", -1000.0), f("2026-04-02", 1010.0)]).unwrap();
    assert!(r > 0.039 && r < 0.042, "{r}");
}

#[test]
fn nothing_to_solve() {
    assert_eq!(xirr(&[]), None);
    assert_eq!(
        xirr(&[f("2026-01-01", -1000.0), f("2026-01-01", 1000.0)]),
        None
    );
    assert_eq!(
        xirr(&[f("2025-01-01", -1000.0), f("2026-01-01", -10.0)]),
        None
    );
}
