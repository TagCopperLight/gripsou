use std::collections::{BTreeMap, HashMap};

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::budget::vocab::CategoryKind;

#[derive(Debug, Clone)]
pub struct DayCategoryRow {
    pub day: NaiveDate,
    pub category_id: Option<Uuid>,
    pub category_kind: Option<CategoryKind>,
    pub amount: Decimal,
    pub txn_count: i64,
    pub fx_missing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slice {
    Category(Uuid),
    Uncategorised,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliceAmount {
    pub slice: Slice,
    pub amount: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Figures {
    pub income: Decimal,
    pub expenses: Decimal,
    pub net: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sankey {
    pub sources: Vec<SliceAmount>,
    pub destinations: Vec<SliceAmount>,
    pub not_spent: Option<Decimal>,
    pub drawn_from_savings: Option<Decimal>,
}

fn sankey_min_share() -> Decimal {
    Decimal::new(2, 2)
}
const SANKEY_MAX_SLICES: usize = 8;

fn category_net_amounts<'a>(
    rows: impl Iterator<Item = &'a DayCategoryRow>,
    kind: CategoryKind,
) -> Vec<(Uuid, Decimal)> {
    let mut index: HashMap<Uuid, usize> = HashMap::new();
    let mut by_category: Vec<(Uuid, Decimal)> = Vec::new();
    for r in rows {
        if r.category_kind == Some(kind)
            && let Some(id) = r.category_id
        {
            match index.get(&id) {
                Some(&i) => by_category[i].1 += r.amount,
                None => {
                    index.insert(id, by_category.len());
                    by_category.push((id, r.amount));
                }
            }
        }
    }
    by_category
}

fn net_outflows<'a>(
    rows: impl Iterator<Item = &'a DayCategoryRow>,
    kind: CategoryKind,
) -> Vec<(Uuid, Decimal)> {
    category_net_amounts(rows, kind)
        .into_iter()
        .map(|(id, total)| (id, -total))
        .filter(|(_, out)| *out > Decimal::ZERO)
        .collect()
}

fn net_inflows<'a>(
    rows: impl Iterator<Item = &'a DayCategoryRow>,
    kind: CategoryKind,
) -> Vec<(Uuid, Decimal)> {
    category_net_amounts(rows, kind)
        .into_iter()
        .filter(|(_, total)| *total > Decimal::ZERO)
        .collect()
}

fn figures_refs(rows: &[&DayCategoryRow]) -> Figures {
    let mut income_by_cat: HashMap<Uuid, Decimal> = HashMap::new();
    let mut expense_by_cat: HashMap<Uuid, Decimal> = HashMap::new();
    let mut income_uncategorised = Decimal::ZERO;
    let mut expenses_uncategorised = Decimal::ZERO;

    for r in rows {
        match (r.category_kind, r.category_id) {
            (Some(CategoryKind::Income), Some(id)) => {
                *income_by_cat.entry(id).or_insert(Decimal::ZERO) += r.amount;
            }
            (Some(CategoryKind::Expense), Some(id)) => {
                *expense_by_cat.entry(id).or_insert(Decimal::ZERO) += r.amount;
            }
            (None, _) => {
                if r.amount > Decimal::ZERO {
                    income_uncategorised += r.amount;
                } else {
                    expenses_uncategorised += -r.amount;
                }
            }
            _ => {}
        }
    }

    let income_categorised: Decimal = income_by_cat
        .into_values()
        .filter(|v| *v > Decimal::ZERO)
        .sum();
    let expenses_categorised: Decimal = expense_by_cat
        .into_values()
        .map(|v| -v)
        .filter(|v| *v > Decimal::ZERO)
        .sum();

    let income = income_categorised + income_uncategorised;
    let expenses = expenses_categorised + expenses_uncategorised;

    Figures {
        income,
        expenses,
        net: income - expenses,
    }
}

pub fn figures(rows: &[DayCategoryRow]) -> Figures {
    let refs: Vec<&DayCategoryRow> = rows.iter().collect();
    figures_refs(&refs)
}

fn side_refs(rows: &[&DayCategoryRow], want_income_side: bool) -> Vec<SliceAmount> {
    let mut out: Vec<SliceAmount> = if want_income_side {
        net_inflows(rows.iter().copied(), CategoryKind::Income)
    } else {
        net_outflows(rows.iter().copied(), CategoryKind::Expense)
    }
    .into_iter()
    .map(|(id, amount)| SliceAmount {
        slice: Slice::Category(id),
        amount,
    })
    .collect();

    let mut uncategorised = Decimal::ZERO;
    for r in rows {
        if r.category_kind.is_some() {
            continue;
        }
        let is_inflow = r.amount > Decimal::ZERO;
        if is_inflow != want_income_side {
            continue;
        }
        uncategorised += if is_inflow { r.amount } else { -r.amount };
    }
    if uncategorised > Decimal::ZERO {
        out.push(SliceAmount {
            slice: Slice::Uncategorised,
            amount: uncategorised,
        });
    }

    out.sort_by_key(|x| std::cmp::Reverse(x.amount));
    out
}

fn collapse(mut slices: Vec<SliceAmount>, expenses_total: Decimal) -> Vec<SliceAmount> {
    let floor = expenses_total * sankey_min_share();
    let keep = slices
        .iter()
        .take(SANKEY_MAX_SLICES)
        .take_while(|x| x.amount >= floor)
        .count();
    if keep == slices.len() {
        return slices;
    }
    let rest: Decimal = slices[keep..].iter().map(|x| x.amount).sum();
    slices.truncate(keep);
    if rest > Decimal::ZERO {
        slices.push(SliceAmount {
            slice: Slice::Other,
            amount: rest,
        });
    }
    slices
}

fn sankey_refs(rows: &[&DayCategoryRow], f: Figures) -> Sankey {
    let sources = collapse(side_refs(rows, true), f.expenses);
    let destinations = collapse(side_refs(rows, false), f.expenses);

    let remainder = f.income - f.expenses;
    let (not_spent, drawn_from_savings) = if remainder > Decimal::ZERO {
        (Some(remainder), None)
    } else if remainder < Decimal::ZERO {
        (None, Some(-remainder))
    } else {
        (None, None)
    };

    Sankey {
        sources,
        destinations,
        not_spent,
        drawn_from_savings,
    }
}

pub fn sankey(rows: &[DayCategoryRow]) -> Sankey {
    let refs: Vec<&DayCategoryRow> = rows.iter().collect();
    let f = figures_refs(&refs);
    sankey_refs(&refs, f)
}

const BREAKDOWN_KEEP: usize = 7;
const MIN_BASELINE_MONTHS: usize = 3;
pub(super) const BASELINE_MONTHS: u32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Month {
    pub year: i32,
    pub month: u32,
}

impl Month {
    pub fn parse(s: &str) -> Option<Month> {
        let (y, m) = s.split_once('-')?;
        if y.len() != 4 || m.len() != 2 {
            return None;
        }
        let month: u32 = m.parse().ok()?;
        if !(1..=12).contains(&month) {
            return None;
        }
        Some(Month {
            year: y.parse().ok()?,
            month,
        })
    }

    pub fn label(&self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }

    pub fn bounds(&self) -> (NaiveDate, NaiveDate) {
        let first = NaiveDate::from_ymd_opt(self.year, self.month, 1).expect("valid month");
        let next = self.next();
        let last = NaiveDate::from_ymd_opt(next.year, next.month, 1)
            .expect("valid month")
            .pred_opt()
            .expect("not the epoch");
        (first, last)
    }

    fn next(&self) -> Month {
        match self.month {
            12 => Month {
                year: self.year + 1,
                month: 1,
            },
            m => Month {
                year: self.year,
                month: m + 1,
            },
        }
    }

    pub fn minus(&self, months: u32) -> Month {
        let total = self.year * 12 + self.month as i32 - 1 - months as i32;
        Month {
            year: total.div_euclid(12),
            month: total.rem_euclid(12) as u32 + 1,
        }
    }

    pub fn containing(day: NaiveDate) -> Month {
        Month {
            year: day.year(),
            month: day.month(),
        }
    }
}

fn by_month(rows: &[DayCategoryRow]) -> BTreeMap<Month, Vec<&DayCategoryRow>> {
    let mut out: BTreeMap<Month, Vec<&DayCategoryRow>> = BTreeMap::new();
    for r in rows {
        out.entry(Month::containing(r.day)).or_default().push(r);
    }
    out
}

fn month_rows<'a>(
    buckets: &'a BTreeMap<Month, Vec<&'a DayCategoryRow>>,
    m: Month,
) -> &'a [&'a DayCategoryRow] {
    buckets.get(&m).map_or(&[], Vec::as_slice)
}

struct MonthSummary {
    figures: Figures,
    expense_side: Vec<SliceAmount>,
}

struct Baseline {
    months: Vec<MonthSummary>,
    slice_totals: HashMap<Slice, Decimal>,
}

fn baseline(buckets: &BTreeMap<Month, Vec<&DayCategoryRow>>, selected: Month) -> Option<Baseline> {
    let first_month = *buckets.keys().next()?;
    let months: Vec<MonthSummary> = (1..=BASELINE_MONTHS)
        .rev()
        .map(|back| selected.minus(back))
        .filter(|m| *m >= first_month)
        .map(|m| {
            let rows = month_rows(buckets, m);
            MonthSummary {
                figures: figures_refs(rows),
                expense_side: side_refs(rows, false),
            }
        })
        .collect();

    if months.len() < MIN_BASELINE_MONTHS {
        return None;
    }

    let mut slice_totals: HashMap<Slice, Decimal> = HashMap::new();
    for m in &months {
        for x in &m.expense_side {
            *slice_totals.entry(x.slice).or_insert(Decimal::ZERO) += x.amount;
        }
    }

    Some(Baseline {
        months,
        slice_totals,
    })
}

fn baseline_figures(b: &Baseline) -> Figures {
    let n = Decimal::from(b.months.len().max(1));
    let mut income = Decimal::ZERO;
    let mut expenses = Decimal::ZERO;
    let mut net = Decimal::ZERO;
    for m in &b.months {
        income += m.figures.income;
        expenses += m.figures.expenses;
        net += m.figures.net;
    }
    Figures {
        income: income / n,
        expenses: expenses / n,
        net: net / n,
    }
}

fn baseline_for_slice(b: &Baseline, slice: Slice) -> Decimal {
    let n = Decimal::from(b.months.len().max(1));
    b.slice_totals.get(&slice).copied().unwrap_or(Decimal::ZERO) / n
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakdownEntry {
    pub slice: Slice,
    pub amount: Decimal,
    pub txn_count: i64,
    pub avg12: Option<Decimal>,
}

pub fn breakdown(rows: &[DayCategoryRow]) -> Vec<BreakdownEntry> {
    let refs: Vec<&DayCategoryRow> = rows.iter().collect();
    breakdown_against(&refs, None)
}

fn breakdown_against(rows: &[&DayCategoryRow], baseline: Option<&Baseline>) -> Vec<BreakdownEntry> {
    let amounts = side_refs(rows, false);

    let mut counts: HashMap<Slice, i64> = HashMap::with_capacity(amounts.len());
    for r in rows {
        let slice = match (r.category_kind, r.category_id) {
            (Some(CategoryKind::Expense), Some(id)) => Slice::Category(id),
            (None, _) if r.amount < Decimal::ZERO => Slice::Uncategorised,
            _ => continue,
        };
        *counts.entry(slice).or_insert(0) += r.txn_count;
    }
    let count_of = |slice: Slice| counts.get(&slice).copied().unwrap_or(0);

    let keep = amounts.len().min(BREAKDOWN_KEEP);
    let mut out: Vec<BreakdownEntry> = amounts[..keep]
        .iter()
        .map(|x| BreakdownEntry {
            slice: x.slice,
            amount: x.amount,
            txn_count: count_of(x.slice),
            avg12: baseline.map(|b| baseline_for_slice(b, x.slice)),
        })
        .collect();

    if amounts.len() > keep {
        let rest: Decimal = amounts[keep..].iter().map(|x| x.amount).sum();
        let rest_count: i64 = amounts[keep..].iter().map(|x| count_of(x.slice)).sum();
        out.push(BreakdownEntry {
            slice: Slice::Other,
            amount: rest,
            txn_count: rest_count,
            avg12: None,
        });
    }
    out
}

const TREND_KEEP: usize = SANKEY_MAX_SLICES;
const TREND_ANCHOR_KEEP: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendSeries {
    pub slice: Slice,
    pub values: Vec<Decimal>,
}

pub fn trend(rows: &[DayCategoryRow], anchor: Month, months: u32, fold: Option<Uuid>) -> Trend {
    let axis: Vec<Month> = (0..months).rev().map(|back| anchor.minus(back)).collect();

    let buckets = by_month(rows);
    let per_month: Vec<Vec<SliceAmount>> = axis
        .iter()
        .map(|m| side_refs(month_rows(&buckets, *m), false))
        .collect();
    let foldable = |s: Slice| fold.is_some_and(|id| s == Slice::Category(id));

    let mut totals_idx: HashMap<Slice, usize> = HashMap::new();
    let mut totals: Vec<(Slice, Decimal)> = Vec::new();
    for month in &per_month {
        for x in month {
            match totals_idx.get(&x.slice) {
                Some(&i) => totals[i].1 += x.amount,
                None => {
                    totals_idx.insert(x.slice, totals.len());
                    totals.push((x.slice, x.amount));
                }
            }
        }
    }
    totals.sort_by_key(|(_, total)| std::cmp::Reverse(*total));

    let anchor_top = per_month
        .last()
        .into_iter()
        .flatten()
        .map(|x| x.slice)
        .filter(|s| !foldable(*s))
        .take(TREND_ANCHOR_KEEP);
    let by_total = totals.iter().map(|(s, _)| *s).filter(|s| !foldable(*s));
    let mut kept: Vec<Slice> = Vec::with_capacity(TREND_KEEP);
    for slice in anchor_top.chain(by_total) {
        if kept.len() == TREND_KEEP {
            break;
        }
        if !kept.contains(&slice) {
            kept.push(slice);
        }
    }
    kept.sort_by_key(|s| totals.iter().position(|(t, _)| t == s));

    let amount_of = |month: &[SliceAmount], slice: Slice| {
        month
            .iter()
            .find(|x| x.slice == slice)
            .map(|x| x.amount)
            .unwrap_or(Decimal::ZERO)
    };

    let mut series: Vec<TrendSeries> = kept
        .iter()
        .map(|slice| TrendSeries {
            slice: *slice,
            values: per_month.iter().map(|m| amount_of(m, *slice)).collect(),
        })
        .collect();

    if totals.len() > kept.len() {
        series.push(TrendSeries {
            slice: Slice::Other,
            values: per_month
                .iter()
                .map(|m| {
                    m.iter()
                        .filter(|x| !kept.contains(&x.slice))
                        .map(|x| x.amount)
                        .sum()
                })
                .collect(),
        });
    }

    Trend {
        months: axis,
        series,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trend {
    pub months: Vec<Month>,
    pub series: Vec<TrendSeries>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Month(Month),
    Range { from: NaiveDate, to: NaiveDate },
}

impl Period {
    pub fn bounds(&self) -> (NaiveDate, NaiveDate) {
        match *self {
            Period::Month(m) => m.bounds(),
            Period::Range { from, to } => (from, to),
        }
    }

    pub(super) fn window(&self) -> (NaiveDate, NaiveDate) {
        let (from, to) = self.bounds();
        match *self {
            Period::Month(m) => (m.minus(BASELINE_MONTHS).bounds().0, to),
            Period::Range { .. } => (from, to),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Comparison {
    pub prev_month: Figures,
    pub avg12: Figures,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub txn_count: i64,
    pub fx_missing: bool,
    pub figures: Figures,
    pub comparison: Option<Comparison>,
    pub sankey: Sankey,
    pub breakdown: Vec<BreakdownEntry>,
}

pub fn summarise(window: &[DayCategoryRow], period: Period) -> Summary {
    match period {
        Period::Month(m) => {
            let buckets = by_month(window);
            let base = baseline(&buckets, m);
            let comparison = base.as_ref().map(|b| Comparison {
                prev_month: figures_refs(month_rows(&buckets, m.minus(1))),
                avg12: baseline_figures(b),
            });
            let period_rows = month_rows(&buckets, m);
            let figs = figures_refs(period_rows);
            Summary {
                txn_count: period_rows.iter().map(|r| r.txn_count).sum(),
                fx_missing: period_rows.iter().any(|r| r.fx_missing),
                figures: figs,
                comparison,
                sankey: sankey_refs(period_rows, figs),
                breakdown: breakdown_against(period_rows, base.as_ref()),
            }
        }
        Period::Range { from, to } => {
            let period_rows: Vec<&DayCategoryRow> = window
                .iter()
                .filter(|r| r.day >= from && r.day <= to)
                .collect();
            let figs = figures_refs(&period_rows);
            Summary {
                txn_count: period_rows.iter().map(|r| r.txn_count).sum(),
                fx_missing: period_rows.iter().any(|r| r.fx_missing),
                figures: figs,
                comparison: None,
                sankey: sankey_refs(&period_rows, figs),
                breakdown: breakdown_against(&period_rows, None),
            }
        }
    }
}
