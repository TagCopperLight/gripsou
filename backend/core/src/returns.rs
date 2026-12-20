use std::collections::{HashMap, HashSet};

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

    let mut terms: Vec<(f64, f64)> = Vec::with_capacity(flows.len());
    for f in flows {
        terms.push((f.amount, (f.day - first).num_days() as f64 / 365.0));
    }

    let eval_npv = |r: f64| -> f64 {
        let ln_base = (1.0 + r).ln();
        let mut s = 0.0;
        for &(amt, y) in &terms {
            s += amt * (-y * ln_base).exp();
        }
        s
    };

    let eval_npv_and_deriv = |r: f64| -> (f64, f64) {
        let base = 1.0 + r;
        let inv_base = 1.0 / base;
        let ln_base = base.ln();
        let mut s = 0.0;
        let mut ds = 0.0;
        for &(amt, y) in &terms {
            let term = amt * (-y * ln_base).exp();
            s += term;
            ds -= term * y * inv_base;
        }
        (s, ds)
    };

    let (mut lo, mut hi) = (-0.9999_f64, 1.0e9_f64);
    let at_lo = eval_npv(lo);
    let at_hi = eval_npv(hi);
    if !at_lo.is_finite() || !at_hi.is_finite() || at_lo == 0.0 || at_hi == 0.0 {
        return None;
    }
    if at_lo.signum() == at_hi.signum() {
        return None;
    }

    let lo_sign = at_lo.signum();
    let mut r = 0.1_f64;
    let mut prev_step = hi - lo;

    for _ in 0..300 {
        if (hi - lo) <= 1e-12 {
            return Some(lo + (hi - lo) * 0.5);
        }
        let (f_r, df_r) = eval_npv_and_deriv(r);
        if f_r == 0.0 {
            return Some(r);
        }
        if f_r.is_finite() {
            if f_r.signum() == lo_sign {
                lo = r;
            } else {
                hi = r;
            }
        }
        let mut next_r = lo + (hi - lo) * 0.5;
        if f_r.is_finite() && df_r.is_finite() && df_r != 0.0 {
            let cand = r - f_r / df_r;
            let step = (cand - r).abs();
            if cand > lo && cand < hi && step < prev_step * 0.75 {
                if step <= 1e-12 {
                    let eps = 1e-12_f64.max(cand.abs() * 1e-12);
                    let f_minus = eval_npv((cand - eps).max(lo));
                    let f_plus = eval_npv((cand + eps).min(hi));
                    if f_minus.is_finite()
                        && f_plus.is_finite()
                        && (f_minus == 0.0 || f_plus == 0.0 || f_minus.signum() != f_plus.signum())
                    {
                        return Some(cand);
                    }
                }
                prev_step = step;
                next_r = cand;
            } else {
                prev_step = hi - lo;
            }
        } else {
            prev_step = hi - lo;
        }
        if next_r == r || next_r == lo || next_r == hi {
            return Some(lo + (hi - lo) * 0.5);
        }
        r = next_r;
    }
    Some(lo + (hi - lo) * 0.5)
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
    let mut missing: Vec<Missing> = Vec::new();
    let mut unvalued: Vec<Missing> = Vec::new();
    let mut complete_ids: HashSet<Uuid> = HashSet::with_capacity(positions.len());
    let mut value = Decimal::ZERO;
    let mut account_all_complete: HashMap<Uuid, bool> = HashMap::new();

    for p in positions {
        let ok = p.complete && !p.fx_missing;
        if !p.complete {
            missing.push(Missing {
                holding_id: p.holding_id,
                name: p.name.clone(),
            });
        } else if p.fx_missing {
            unvalued.push(Missing {
                holding_id: p.holding_id,
                name: p.name.clone(),
            });
        } else {
            complete_ids.insert(p.holding_id);
            value += p.value;
        }
        account_all_complete
            .entry(p.account_id)
            .and_modify(|v| *v &= ok)
            .or_insert(ok);
    }
    missing.sort_by(|a, b| a.name.cmp(&b.name));
    unvalued.sort_by(|a, b| a.name.cmp(&b.name));

    let mut first_lot_by_account: HashMap<Uuid, NaiveDate> = HashMap::new();
    for f in flows {
        if f.holding_id.is_some_and(|h| complete_ids.contains(&h)) {
            first_lot_by_account
                .entry(f.account_id)
                .and_modify(|d| *d = (*d).min(f.day))
                .or_insert(f.day);
        }
    }

    let mut invested_acc: Option<Decimal> = Some(Decimal::ZERO);
    let mut received_acc: Option<Decimal> = Some(Decimal::ZERO);
    let mut since: Option<NaiveDate> = None;
    let mut solved: Vec<Flow> = Vec::with_capacity(flows.len() + 1);
    let mut all_f64_ok = true;

    for f in flows {
        let included = match f.holding_id {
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
        if !included {
            continue;
        }
        if f.buy {
            invested_acc = invested_acc.zip(f.amount).map(|(a, b)| a + b);
        } else {
            received_acc = received_acc.zip(f.amount).map(|(a, b)| a + b);
        }
        if f.holding_id.is_some() {
            since = Some(since.map_or(f.day, |cur| cur.min(f.day)));
        }
        if all_f64_ok {
            if let Some(amt) = f.amount.and_then(|d| d.to_f64()) {
                solved.push(Flow {
                    day: f.day,
                    amount: amt,
                });
            } else {
                all_f64_ok = false;
            }
        }
    }

    let invested = invested_acc.map(|a| -a);
    let received = received_acc;

    let annualised = since.and_then(|_| {
        if !all_f64_ok {
            return None;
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

    let mut pos_by_acct: HashMap<Uuid, Vec<&Position>> = HashMap::new();
    let mut account_order: Vec<Uuid> = Vec::new();
    for p in positions {
        pos_by_acct
            .entry(p.account_id)
            .or_insert_with(|| {
                account_order.push(p.account_id);
                Vec::new()
            })
            .push(p);
    }

    let mut flows_by_acct: HashMap<Uuid, Vec<&CashFlow>> =
        HashMap::with_capacity(account_order.len());
    for f in flows {
        if pos_by_acct.contains_key(&f.account_id) {
            flows_by_acct.entry(f.account_id).or_default().push(f);
        }
    }

    let mut accounts: Vec<AccountReturn> = account_order
        .into_iter()
        .map(|id| {
            let ps = pos_by_acct.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            let fs = flows_by_acct.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            AccountReturn {
                account_id: id,
                figures: scope_return(ps, fs, today),
            }
        })
        .collect();
    accounts.sort_by_key(|a| std::cmp::Reverse(a.figures.value));

    Returns { total, accounts }
}
