//! Pure: the loader in `repo::returns` gathers the inputs.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use uuid::Uuid;

/// Negative when money goes in (a buy), positive when it comes out (a sale, a dividend,
/// today's value).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flow {
    pub day: NaiveDate,
    pub amount: f64,
}

/// The yearly rate `r` with `Σ amount · (1 + r)^(−days / 365) = 0`, counting days from the first
/// flow. `None` when there is nothing to solve: no flows, all on one day, or no sign change over
/// the search range. Bisection, not Newton: no starting guess to get wrong. Flows of mixed shape
/// can have several roots; one is returned.
pub fn xirr(flows: &[Flow]) -> Option<f64> {
    let first = flows.iter().map(|f| f.day).min()?;
    let last = flows.iter().map(|f| f.day).max()?;
    if first == last {
        return None;
    }
    let npv = |r: f64| -> f64 {
        flows
            .iter()
            .map(|f| f.amount / (1.0 + r).powf((f.day - first).num_days() as f64 / 365.0))
            .sum()
    };
    // Just above a total loss, up to a billion-fold gain a year.
    let (mut lo, mut hi) = (-0.9999_f64, 1.0e9_f64);
    let at_lo = npv(lo);
    let at_hi = npv(hi);
    if !at_lo.is_finite() || !at_hi.is_finite() || at_lo == 0.0 || at_hi == 0.0 {
        return None;
    }
    if at_lo.signum() == at_hi.signum() {
        return None;
    }
    for _ in 0..300 {
        let mid = lo + (hi - lo) / 2.0;
        if mid == lo || mid == hi || (hi - lo) <= 1e-12 {
            return Some(mid);
        }
        let at_mid = npv(mid);
        if at_mid == 0.0 {
            return Some(mid);
        }
        if at_mid.signum() == at_lo.signum() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo + (hi - lo) / 2.0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub holding_id: Uuid,
    pub account_id: Uuid,
    pub name: String,
    pub complete: bool,
    pub value: Decimal,
    pub fx_missing: bool,
}

/// `holding_id` is none for dividends: transactions carry no instrument. `amount` is `None`
/// when that day's rate is missing.
#[derive(Debug, Clone, PartialEq)]
pub struct CashFlow {
    pub holding_id: Option<Uuid>,
    pub account_id: Uuid,
    pub day: NaiveDate,
    pub amount: Option<Decimal>,
    pub buy: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Missing {
    pub holding_id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScopeReturn {
    /// Per year, as a ratio (0.071 = +7.1 %/yr).
    pub annualised: Option<f64>,
    pub since: Option<NaiveDate>,
    /// `None` when a rate is missing for one of them.
    pub invested: Option<Decimal>,
    /// `None` when a rate is missing for one of them.
    pub received: Option<Decimal>,
    pub value: Decimal,
    pub missing: Vec<Missing>,
    pub unvalued: Vec<Missing>,
}

impl ScopeReturn {
    pub fn invested_cents(&self) -> Option<Decimal> {
        self.invested.map(|d| d.round_dp(2))
    }

    pub fn received_cents(&self) -> Option<Decimal> {
        self.received.map(|d| d.round_dp(2))
    }

    /// The money the return annualises. `None` when a rate is missing for a flow it needs.
    pub fn gain(&self) -> Option<Decimal> {
        self.invested_cents()
            .zip(self.received_cents())
            .map(|(i, r)| self.value.round_dp(2) + r - i)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccountReturn {
    pub account_id: Uuid,
    pub figures: ScopeReturn,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Returns {
    pub total: ScopeReturn,
    pub accounts: Vec<AccountReturn>,
}

pub fn scope_return(positions: &[&Position], flows: &[&CashFlow], today: NaiveDate) -> ScopeReturn {
    let listed = |keep: &dyn Fn(&Position) -> bool| {
        let mut v: Vec<Missing> = positions
            .iter()
            .filter(|p| keep(p))
            .map(|p| Missing {
                holding_id: p.holding_id,
                name: p.name.clone(),
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    };
    let missing = listed(&|p| !p.complete);
    let unvalued = listed(&|p| p.complete && p.fx_missing);

    let complete_ids: std::collections::HashSet<Uuid> = positions
        .iter()
        .filter(|p| p.complete && !p.fx_missing)
        .map(|p| p.holding_id)
        .collect();
    let value: Decimal = positions
        .iter()
        .filter(|p| p.complete && !p.fx_missing)
        .map(|p| p.value)
        .sum();
    // A dividend counts only when every position of its account in scope is complete (else it
    // may pay for a holding whose purchases we don't know), from the account's first purchase.
    let mut account_all_complete: std::collections::HashMap<Uuid, bool> =
        std::collections::HashMap::new();
    for p in positions {
        let ok = p.complete && !p.fx_missing;
        account_all_complete
            .entry(p.account_id)
            .and_modify(|v| *v &= ok)
            .or_insert(ok);
    }
    let mut first_lot_by_account: std::collections::HashMap<Uuid, NaiveDate> =
        std::collections::HashMap::new();
    for f in flows {
        if f.holding_id.is_some_and(|h| complete_ids.contains(&h)) {
            first_lot_by_account
                .entry(f.account_id)
                .and_modify(|d| *d = (*d).min(f.day))
                .or_insert(f.day);
        }
    }
    let counts = |f: &CashFlow| match f.holding_id {
        Some(h) => complete_ids.contains(&h),
        None => {
            account_all_complete
                .get(&f.account_id)
                .copied()
                .unwrap_or(false)
                && first_lot_by_account
                    .get(&f.account_id)
                    .is_some_and(|first| f.day >= *first)
        }
    };
    let included: Vec<&&CashFlow> = flows.iter().filter(|f| counts(f)).collect();
    // Same flows as the return, so the two can't tell different stories about one account.
    let total = |buy: bool| -> Option<Decimal> {
        included
            .iter()
            .filter(|f| f.buy == buy)
            .map(|f| f.amount)
            .sum::<Option<Decimal>>()
    };
    let invested = total(true).map(|a| -a);
    let received = total(false);
    let since = included
        .iter()
        .filter(|f| f.holding_id.is_some())
        .map(|f| f.day)
        .min();

    let annualised = since.and_then(|_| {
        let mut solved: Vec<Flow> = Vec::with_capacity(included.len() + 1);
        for f in &included {
            solved.push(Flow {
                day: f.day,
                amount: f.amount?.to_f64()?,
            });
        }
        solved.push(Flow {
            day: today,
            amount: value.to_f64()?,
        });
        xirr(&solved)
    });

    ScopeReturn {
        annualised,
        since,
        invested,
        received,
        value,
        missing,
        unvalued,
    }
}

pub fn returns(positions: &[Position], flows: &[CashFlow], today: NaiveDate) -> Returns {
    let all_positions: Vec<&Position> = positions.iter().collect();
    let all_flows: Vec<&CashFlow> = flows.iter().collect();
    let total = scope_return(&all_positions, &all_flows, today);

    let mut account_ids: Vec<Uuid> = Vec::new();
    for p in positions {
        if !account_ids.contains(&p.account_id) {
            account_ids.push(p.account_id);
        }
    }
    let mut accounts: Vec<AccountReturn> = account_ids
        .into_iter()
        .map(|id| {
            let ps: Vec<&Position> = positions.iter().filter(|p| p.account_id == id).collect();
            let fs: Vec<&CashFlow> = flows.iter().filter(|f| f.account_id == id).collect();
            AccountReturn {
                account_id: id,
                figures: scope_return(&ps, &fs, today),
            }
        })
        .collect();
    accounts.sort_by_key(|a| std::cmp::Reverse(a.figures.value));

    Returns { total, accounts }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
