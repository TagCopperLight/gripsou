use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flow {
    pub day: NaiveDate,
    pub amount: f64,
}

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
    pub annualised: Option<f64>,
    pub since: Option<NaiveDate>,
    pub invested: Option<Decimal>,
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
