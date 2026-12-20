use std::collections::HashMap;

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::budget::overview::calc::DayCategoryRow;
use crate::budget::vocab::CategoryKind;
use crate::error::CoreError;
use crate::pg_decimal::{PgDateVec, PgDecimalVec};
use crate::valuation;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Granularity {
    Day = 0,
    Month = 1,
    Whole = 2,
}

async fn category_totals(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
    granularity: Granularity,
) -> Result<Vec<DayCategoryRow>, CoreError> {
    let fx_fut = valuation::load_fx_table(pool, user_id, Some(from), Some(to));

    let mode = granularity as i16;
    let rows_fut = sqlx::query!(
        r#"
        with meta as materialized (
            select (select s.base_currency from app_settings s where s.id = 1) as base_currency,
                   u.currency as reporting_currency
            from users u
            where u.id = $1
        ),
        raw as (
            select case
                       when coalesce(a.currency = m.reporting_currency and a.currency = m.base_currency, false) then
                           case $5::smallint
                               when 1 then date_trunc('month', t.spent_on)::date
                               when 2 then $2
                               else t.spent_on
                           end
                       else t.spent_on
                   end as bucket_day,
                   not coalesce(a.currency = m.reporting_currency and a.currency = m.base_currency, false) as needs_fx,
                   a.currency as account_currency,
                   case when budget_orphan_transfer(t.category_source, t.transfer_pair_id) then null
                        else t.budget_category_id end as category_id,
                   case when budget_orphan_transfer(t.category_source, t.transfer_pair_id) then null
                        else bc.kind end as category_kind,
                   case when t.budget_category_id is null
                             or budget_orphan_transfer(t.category_source, t.transfer_pair_id)
                        then sign(t.amount)::smallint
                        else 0::smallint end as uncategorised_sign,
                   t.amount
            from transaction t
            cross join meta m
            join account a    on a.id = t.account_id
            join connection c on c.id = a.connection_id
            left join budget_category bc on bc.id = t.budget_category_id
            where c.user_id = $1
              and not budget_investment_leg(t.type)
              and t.spent_on between $2 and $3
              and t.transfer_pair_id is null
              and (
                  budget_orphan_transfer(t.category_source, t.transfer_pair_id)
                  or bc.kind is distinct from $4
              )
        ),
        by_day as (
            select needs_fx, bucket_day, account_currency, category_id, category_kind,
                   uncategorised_sign, coalesce(sum(amount), 0) as amount, count(*) as txn_count
            from raw
            group by needs_fx, bucket_day, account_currency, category_id, category_kind, uncategorised_sign
        )
        select needs_fx as "needs_fx!",
               account_currency as "account_currency!",
               category_id as "category_id?",
               category_kind as "category_kind?: CategoryKind",
               uncategorised_sign as "uncategorised_sign!",
               array_agg(bucket_day) as "days!: PgDateVec",
               array_agg(amount) as "amounts!: PgDecimalVec",
               array_agg(txn_count) as "counts!"
        from by_day
        group by needs_fx, account_currency, category_id, category_kind, uncategorised_sign
        "#,
        user_id,
        from,
        to,
        CategoryKind::Neutral as CategoryKind,
        mode,
    )
    .fetch_all(pool);

    let (fx_opt, grouped_rows) =
        tokio::try_join!(fx_fut, async { rows_fut.await.map_err(CoreError::from) },)?;

    let Some(fx) = fx_opt else {
        return Ok(Vec::new());
    };
    if grouped_rows.is_empty() {
        return Ok(Vec::new());
    }

    let any_fx = grouped_rows.iter().any(|r| r.needs_fx);
    if !any_fx {
        let total_entries: usize = grouped_rows.iter().map(|r| r.days.0.len()).sum();
        let mut out = Vec::with_capacity(total_entries);
        for r in grouped_rows {
            for ((&day, &amount), &txn_count) in r.days.0.iter().zip(&r.amounts.0).zip(&r.counts) {
                out.push(DayCategoryRow {
                    day,
                    category_id: r.category_id,
                    category_kind: r.category_kind,
                    amount,
                    txn_count,
                    fx_missing: false,
                });
            }
        }
        if granularity == Granularity::Day {
            out.sort_by(|a, b| {
                a.day
                    .cmp(&b.day)
                    .then_with(|| a.category_id.is_none().cmp(&b.category_id.is_none()))
                    .then_with(|| a.category_id.cmp(&b.category_id))
            });
        }
        return Ok(out);
    }

    type Key = (NaiveDate, Option<Uuid>, Option<CategoryKind>, i16);
    let mut agg: HashMap<Key, (Decimal, i64, bool)> =
        HashMap::with_capacity(grouped_rows.len() * 4);

    for r in &grouped_rows {
        for ((&day, &amount), &txn_count) in r.days.0.iter().zip(&r.amounts.0).zip(&r.counts) {
            let target_day = match granularity {
                Granularity::Day => day,
                Granularity::Month => {
                    NaiveDate::from_ymd_opt(day.year(), day.month(), 1).expect("valid month start")
                }
                Granularity::Whole => from,
            };
            let key: Key = (
                target_day,
                r.category_id,
                r.category_kind,
                r.uncategorised_sign,
            );
            let entry = agg.entry(key).or_insert((Decimal::ZERO, 0, false));
            entry.1 += txn_count;
            if !r.needs_fx {
                entry.0 += amount;
            } else {
                match fx.convert_to_reporting(amount, &r.account_currency, day) {
                    Some(v) => entry.0 += v,
                    None => entry.2 = true,
                }
            }
        }
    }

    let mut out: Vec<DayCategoryRow> = agg
        .into_iter()
        .map(
            |((day, category_id, category_kind, _), (amount, txn_count, fx_missing))| {
                DayCategoryRow {
                    day,
                    category_id,
                    category_kind,
                    amount,
                    txn_count,
                    fx_missing,
                }
            },
        )
        .collect();

    if granularity == Granularity::Day {
        out.sort_by(|a, b| {
            a.day
                .cmp(&b.day)
                .then_with(|| a.category_id.is_none().cmp(&b.category_id.is_none()))
                .then_with(|| a.category_id.cmp(&b.category_id))
        });
    }

    Ok(out)
}

pub async fn day_category_totals(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<DayCategoryRow>, CoreError> {
    category_totals(pool, user_id, from, to, Granularity::Day).await
}

pub async fn month_category_totals(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<DayCategoryRow>, CoreError> {
    category_totals(pool, user_id, from, to, Granularity::Month).await
}

pub async fn range_category_totals(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<DayCategoryRow>, CoreError> {
    category_totals(pool, user_id, from, to, Granularity::Whole).await
}
