use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::{Decimal, RoundingStrategy};
use uuid::Uuid;

use crate::error::CoreError;
use crate::repo::holding::{OwnedHolding, owned_holding};
use crate::repo::lot::{LOT_DECIMAL_PLACES, LotSide};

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
    let rows = sqlx::query!(
        r#"
        with snaps as (
            select h.id as holding_id, h.instrument_id, s.as_of, s.quantity,
                   lag(s.quantity) over w as prev_qty,
                   lag(s.as_of)    over w as prev_day,
                   row_number()    over w as rn
            from holding h
            join instrument i       on i.id = h.instrument_id and i.kind <> 'cash'
            join holding_snapshot s on s.holding_id = h.id
            where h.account_id = $1
            window w as (partition by h.id order by s.as_of)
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
        open_jumps as (
            select j.holding_id, j.instrument_id, j.day, j.dq,
                   least(j.prev_day + 1, j.day - 3) as win_from,
                   j.day + 3 as win_to,
                   b.explained_qty <> h.quantity
                   and not exists (
                       select 1 from lot l
                       where l.holding_id = j.holding_id
                         and l.side = case when j.dq > 0 then 'buy' else 'sell' end
                         and l.acquired_on between least(j.prev_day + 1, j.day - 3)
                                               and j.day + 3
                   ) as "open"
            from jumps j
            join holding h on h.id = j.holding_id
            join lateral lot_basis(array[h.id], array[user_today($3)]) b on true
        )
        select oj.holding_id as "holding_id!", oj.day as "day!", oj.dq as "dq!", oj."open" as "open!",
               c.id as "txn_id?", c.day as "txn_day?", c.amount as "amount?"
        from open_jumps oj
        -- Matched on the execution day (`spent_on`), not the cash settlement day: that is the
        -- lot's date and the day whose price the amount reflects.
        left join lateral (
            select t.id, t.spent_on as day, t.amount
            from transaction t
            cross join lateral (
                select fx_convert(abs(oj.dq), unit_value_asof(oj.instrument_id, t.spent_on),
                                  fx_asof($2, t.spent_on)) as expected
            ) e
            where t.account_id = $1
              and budget_investment_leg(t.type)
              and t.spent_on between oj.win_from and oj.win_to
              and abs(t.amount) between 0.95 * e.expected and 1.05 * e.expected
        ) c on true
        order by oj.holding_id, oj.day, c.day, c.id
        "#,
        holding.account_id,
        holding.account_currency,
        user_id,
    )
    .fetch_all(pool)
    .await?;

    let mut jumps: Vec<Jump> = Vec::new();
    for r in rows {
        let same = jumps
            .last()
            .is_some_and(|j| j.holding_id == r.holding_id && j.day == r.day);
        if !same {
            jumps.push(Jump {
                holding_id: r.holding_id,
                day: r.day,
                dq: r.dq,
                open: r.open,
                candidates: Vec::new(),
            });
        }
        if let (Some(txn_id), Some(day), Some(amount)) = (r.txn_id, r.txn_day, r.amount) {
            jumps
                .last_mut()
                .expect("pushed above")
                .candidates
                .push(Candidate {
                    txn_id,
                    day,
                    amount,
                });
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
