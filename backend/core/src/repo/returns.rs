use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::error::CoreError;
use crate::returns::{CashFlow, Position};

pub struct ReturnInputs {
    pub today: NaiveDate,
    pub positions: Vec<Position>,
    pub flows: Vec<CashFlow>,
}

pub async fn load(pool: &sqlx::PgPool, user_id: Uuid) -> Result<ReturnInputs, CoreError> {
    let today_fut = crate::repo::prefs::today(pool, user_id);
    let positions_fut = crate::repo::valuation::security_positions(pool, user_id);

    // `security_positions` skips quantity 0, but sold-out lots are part of what the money earned.
    let sold_out_fut = sqlx::query!(
        r#"
        with sold as materialized (
            select h.id as holding_id, h.account_id, i.name
            from holding h
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            join instrument i on i.id = h.instrument_id
            where c.user_id = $1 and h.quantity = 0 and i.kind <> 'cash'
              and exists (select 1 from lot l where l.holding_id = h.id)
        ),
        lb as (
            select * from lot_basis(
                array(select holding_id from sold),
                array[user_today($1)]
            )
        )
        select s.holding_id as "holding_id!", s.account_id as "account_id!",
               s.name as "name!", lb.explained_qty as "explained!"
        from sold s
        join lb on lb.holding_id = s.holding_id
        "#,
        user_id,
    )
    .fetch_all(pool);

    // A NULL amount means a rate is missing for that day. A dividend's day is the day it
    // reached the balance, as the backfill dates every cash move.
    let flows_fut = sqlx::query!(
        r#"
        with user_accounts as materialized (
            select a.id, a.currency, account_trusts_booked_on(a.id) as trusts_booked_on
            from account a
            join connection c on c.id = a.connection_id
            where c.user_id = $1
        ),
        raw_flows as materialized (
            select l.holding_id as holding_id, h.account_id, a.currency as account_currency,
                   l.acquired_on as day, l.side = 'buy' as buy,
                   lot_cash_amount(l.side, l.quantity, l.unit_price, l.fee) as native_amount
            from lot l
            join holding h        on h.id = l.holding_id
            join user_accounts a  on a.id = h.account_id
            join instrument i     on i.id = h.instrument_id
            where i.kind <> 'cash'
            union all
            select null::uuid, t.account_id, a.currency,
                   txn_day(a.trusts_booked_on, t.booked_on, t.spent_on),
                   false, t.amount
            from transaction t
            join user_accounts a on a.id = t.account_id
            where t.type = 'dividend'
        ),
        reporting as (
            select currency as code from users where id = $1
        ),
        grid as materialized (
            select as_of, currency, rate
            from fx_grid(
                array(select distinct day from raw_flows),
                array(
                    select distinct account_currency from raw_flows
                    union
                    select code from reporting
                )
            )
        ),
        rates as materialized (
            select g.as_of, g.currency, g.rate as account_rate, r.rate as reporting_rate
            from grid g
            left join grid r
              on r.as_of = g.as_of
             and r.currency = (select code from reporting)
        )
        select rf.holding_id as "holding_id?",
               rf.account_id as "account_id!",
               rf.day as "day!",
               rf.buy as "buy!",
               fx_convert(rf.native_amount, r.account_rate, r.reporting_rate) as "amount?"
        from raw_flows rf
        left join rates r on r.as_of = rf.day and r.currency = rf.account_currency
        "#,
        user_id,
    )
    .fetch_all(pool);

    let (today, sec_positions, sold_out, rows) = tokio::try_join!(
        today_fut,
        positions_fut,
        async { sold_out_fut.await.map_err(CoreError::from) },
        async { flows_fut.await.map_err(CoreError::from) },
    )?;

    let mut positions: Vec<Position> = sec_positions
        .into_iter()
        .map(|h| Position {
            holding_id: h.holding_id,
            account_id: h.account_id,
            name: h.instrument_name,
            complete: h.unexplained_quantity.is_zero(),
            value: h.value,
            fx_missing: h.fx_missing,
        })
        .collect();

    positions.extend(sold_out.into_iter().map(|r| Position {
        holding_id: r.holding_id,
        account_id: r.account_id,
        name: r.name,
        complete: r.explained.is_zero(),
        value: Decimal::ZERO,
        fx_missing: false,
    }));

    let flows = rows
        .into_iter()
        .map(|r| CashFlow {
            holding_id: r.holding_id,
            account_id: r.account_id,
            day: r.day,
            amount: r.amount,
            buy: r.buy,
        })
        .collect();

    Ok(ReturnInputs {
        today,
        positions,
        flows,
    })
}
