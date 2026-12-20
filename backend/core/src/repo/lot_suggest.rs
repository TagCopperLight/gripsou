use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::{Decimal, RoundingStrategy};
use uuid::Uuid;

use crate::error::CoreError;
use crate::pg_decimal::PgDecimal;
use crate::repo::holding::{OwnedHolding, owned_holding};
use crate::repo::lot::{LOT_DECIMAL_PLACES, LotSide};
use crate::valuation::{self, fx_convert};

#[derive(Debug, Clone)]
pub struct Candidate {
    pub txn_id: Uuid,
    pub day: NaiveDate,
    pub amount: Decimal,
}

#[derive(Debug, Clone)]
pub struct Jump {
    pub holding_id: Uuid,
    pub day: NaiveDate,
    pub dq: Decimal,
    pub open: bool,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub holding_id: Uuid,
    pub side: LotSide,
    pub date: NaiveDate,
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub fee: Decimal,
}

pub fn pick(jumps: &[Jump]) -> Vec<Suggestion> {
    let mut claims: HashMap<Uuid, usize> = HashMap::new();
    for j in jumps {
        for c in &j.candidates {
            *claims.entry(c.txn_id).or_default() += 1;
        }
    }

    jumps
        .iter()
        .filter_map(|j| {
            let [c] = j.candidates.as_slice() else {
                return None;
            };
            if !j.open || claims[&c.txn_id] != 1 || j.dq.is_zero() {
                return None;
            }
            let quantity = j.dq.abs();
            let unit_price = (c.amount.abs() / quantity)
                .round_dp_with_strategy(LOT_DECIMAL_PLACES, RoundingStrategy::MidpointAwayFromZero)
                .normalize();
            Some(Suggestion {
                holding_id: j.holding_id,
                side: if j.dq > Decimal::ZERO {
                    LotSide::Buy
                } else {
                    LotSide::Sell
                },
                date: c.day,
                quantity: quantity.normalize(),
                unit_price,
                fee: Decimal::ZERO,
            })
        })
        .collect()
}

async fn account_jumps(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    holding: &OwnedHolding,
) -> Result<Vec<Jump>, CoreError> {
    let jumps_fut = sqlx::query!(
        r#"
        with today as materialized (select user_today($2) as d),
        sec_holdings as materialized (
            select h.id as holding_id, h.instrument_id, h.quantity
            from holding h
            join instrument i on i.id = h.instrument_id
            where h.account_id = $1 and i.kind <> 'cash'
        ),
        snaps as materialized (
            select sh.holding_id, sh.instrument_id, s.as_of, s.quantity,
                   lag(s.quantity) over w as prev_qty,
                   lag(s.as_of)    over w as prev_day,
                   row_number()    over w as rn
            from sec_holdings sh
            join holding_snapshot s on s.holding_id = sh.holding_id
            window w as (partition by sh.holding_id order by s.as_of)
        ),
        jumps as (
            select holding_id, instrument_id, as_of as day, prev_day,
                   quantity - prev_qty as dq
            from snaps
            where rn > 1 and quantity <> prev_qty
            union all
            select sn.holding_id, sn.instrument_id, sn.as_of, w.prev_day, sn.quantity
            from snaps sn
            cross join lateral (
                select max(s2.as_of) as prev_day
                from holding_snapshot s2
                join holding h2 on h2.id = s2.holding_id
                where h2.account_id = $1 and s2.as_of < sn.as_of
            ) w
            where sn.rn = 1 and sn.quantity <> 0 and w.prev_day is not null
        ),
        lot_explained as materialized (
            select l.holding_id,
                   coalesce(
                       sum(case when l.side = 'buy' then l.quantity else -l.quantity end)
                           filter (where l.acquired_on <= t.d),
                       0
                   ) as explained_qty
            from lot l
            cross join today t
            where l.holding_id in (select holding_id from sec_holdings)
            group by l.holding_id
        )
        select j.holding_id as "holding_id!",
               j.instrument_id as "instrument_id!",
               j.day as "day!",
               j.dq as "dq!: PgDecimal",
               least(j.prev_day + 1, j.day - 3) as "win_from!",
               (j.day + 3) as "win_to!",
               (
                   coalesce(le.explained_qty, 0) <> sh.quantity
                   and not exists (
                       select 1 from lot l
                       where l.holding_id = j.holding_id
                         and l.side = case when j.dq > 0 then 'buy' else 'sell' end
                         and l.acquired_on between least(j.prev_day + 1, j.day - 3)
                                               and j.day + 3
                   )
               ) as "open!"
        from jumps j
        join sec_holdings sh on sh.holding_id = j.holding_id
        left join lot_explained le on le.holding_id = j.holding_id
        order by j.holding_id, j.day
        "#,
        holding.account_id,
        user_id,
    )
    .fetch_all(pool);

    let txns_fut = sqlx::query!(
        r#"
        select t.id as "id!",
               t.spent_on as "day!",
               t.amount as "amount!: PgDecimal"
        from transaction t
        where t.account_id = $1
          and budget_investment_leg(t.type)
        order by t.spent_on, t.id
        "#,
        holding.account_id,
    )
    .fetch_all(pool);

    let (jump_rows, inv_txns) =
        tokio::try_join!(async { jumps_fut.await.map_err(CoreError::from) }, async {
            txns_fut.await.map_err(CoreError::from)
        },)?;

    if jump_rows.is_empty() {
        return Ok(Vec::new());
    }

    let mut pairs_inst: Vec<Uuid> = Vec::new();
    let mut pairs_day: Vec<NaiveDate> = Vec::new();
    let mut pair_idx: HashMap<(Uuid, NaiveDate), usize> = HashMap::new();
    let mut jump_txn_ranges: Vec<(usize, usize)> = Vec::with_capacity(jump_rows.len());

    for j in &jump_rows {
        let start = inv_txns.partition_point(|t| t.day < j.win_from);
        let end = inv_txns.partition_point(|t| t.day <= j.win_to);
        jump_txn_ranges.push((start, end));
        for t in &inv_txns[start..end] {
            pair_idx.entry((j.instrument_id, t.day)).or_insert_with(|| {
                let idx = pairs_inst.len();
                pairs_inst.push(j.instrument_id);
                pairs_day.push(t.day);
                idx
            });
        }
    }

    let mut jumps: Vec<Jump> = jump_rows
        .iter()
        .map(|j| Jump {
            holding_id: j.holding_id,
            day: j.day,
            dq: j.dq.0,
            open: j.open,
            candidates: Vec::new(),
        })
        .collect();

    if pairs_inst.is_empty() {
        return Ok(jumps);
    }

    let prices = sqlx::query!(
        r#"
        select p.unit_price as "unit_price?: PgDecimal",
               p.currency as "currency?"
        from unnest($1::uuid[], $2::date[]) with ordinality as q(inst, day, ord)
        left join lateral (
            select p.unit_price, p.currency
            from price p
            where p.instrument_id = q.inst
              and p.ts < ((q.day + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) p on true
        order by q.ord
        "#,
        &pairs_inst,
        &pairs_day,
    )
    .fetch_all(pool)
    .await?;

    let min_day = pairs_day.iter().copied().min();
    let max_day = pairs_day.iter().copied().max();
    let fx_opt = valuation::load_fx_table(pool, user_id, min_day, max_day).await?;

    let low_factor = Decimal::new(95, 2);
    let high_factor = Decimal::new(105, 2);

    for (ji, j) in jump_rows.iter().enumerate() {
        let (start, end) = jump_txn_ranges[ji];
        let abs_dq = j.dq.0.abs();
        for t in &inv_txns[start..end] {
            let pi = pair_idx[&(j.instrument_id, t.day)];
            let (Some(px), Some(cur)) = (prices[pi].unit_price, &prices[pi].currency) else {
                continue;
            };
            let quote_rate = fx_opt.as_ref().and_then(|fx| fx.rate_at(cur, t.day));
            let acct_rate = fx_opt
                .as_ref()
                .and_then(|fx| fx.rate_at(&holding.account_currency, t.day));
            let unit_val = quote_rate.map(|r| px.0 * r);
            let Some(expected) = fx_convert(abs_dq, unit_val, acct_rate) else {
                continue;
            };
            let abs_amt = t.amount.0.abs();
            if abs_amt >= low_factor * expected && abs_amt <= high_factor * expected {
                jumps[ji].candidates.push(Candidate {
                    txn_id: t.id,
                    day: t.day,
                    amount: t.amount.0,
                });
            }
        }
    }

    Ok(jumps)
}

pub async fn suggest_lots(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    holding_id: Uuid,
) -> Result<Vec<Suggestion>, CoreError> {
    let holding = owned_holding(pool, user_id, holding_id).await?;
    let jumps = account_jumps(pool, user_id, &holding).await?;
    Ok(pick(&jumps)
        .into_iter()
        .filter(|s| s.holding_id == holding_id)
        .collect())
}
