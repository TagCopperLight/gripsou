use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::error::CoreError;
use crate::pg_decimal::PgDecimal;
use crate::returns::{CashFlow, Position};
use crate::valuation::{self, basis_from_agg, fx_convert, holding_valuation};

pub struct ReturnInputs {
    pub today: NaiveDate,
    pub positions: Vec<Position>,
    pub flows: Vec<CashFlow>,
}

pub async fn load(pool: &sqlx::PgPool, user_id: Uuid) -> Result<ReturnInputs, CoreError> {
    let fx_fut = valuation::load_fx_table(pool, user_id, None, None);

    let sec_bases_fut = sqlx::query!(
        r#"
        with today as materialized (select user_today($1) as d)
        select h.id           as "holding_id!",
               a.id           as "account_id!",
               a.currency     as "account_currency!",
               i.name         as "instrument_name!",
               h.quantity     as "quantity!: PgDecimal",
               h.cost_basis   as "cost_basis!: PgDecimal",
               px.unit_price  as "price?: PgDecimal",
               px.currency    as "price_currency?",
               snap.value     as "snap_value?: PgDecimal",
               coalesce(la.buy_cost, 0)      as "buy_cost!: PgDecimal",
               coalesce(la.buy_qty, 0)       as "buy_qty!: PgDecimal",
               coalesce(la.explained_now, 0) as "explained_now!: PgDecimal",
               coalesce(la.explained_at, 0)  as "explained_at!: PgDecimal"
        from holding h
        cross join today t
        join account a      on a.id = h.account_id
        join connection c   on c.id = a.connection_id
        join instrument i   on i.id = h.instrument_id
        left join lateral (
            select p.unit_price, p.currency
            from price p
            where p.instrument_id = i.id
              and p.ts < ((t.d + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) px on true
        left join lateral (
            select hs.value
            from holding_snapshot hs
            where hs.holding_id = h.id
            order by hs.as_of desc
            limit 1
        ) snap on true
        left join lateral (
            select sum(l.quantity * l.unit_price + l.fee) filter (where l.side = 'buy') as buy_cost,
                   sum(l.quantity) filter (where l.side = 'buy') as buy_qty,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as explained_now,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) filter (where l.acquired_on <= t.d) as explained_at
            from lot l
            where l.holding_id = h.id
        ) la on true
        where c.user_id = $1 and h.quantity <> 0 and i.kind <> 'cash'
        order by h.id
        "#,
        user_id,
    )
    .fetch_all(pool);

    let sold_out_fut = sqlx::query!(
        r#"
        with today as materialized (select user_today($1) as d)
        select h.id as "holding_id!",
               h.account_id as "account_id!",
               i.name as "name!",
               coalesce(
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end)
                       filter (where l.acquired_on <= t.d),
                   0
               ) as "explained!: PgDecimal"
        from holding h
        cross join today t
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        join instrument i on i.id = h.instrument_id
        join lot l        on l.holding_id = h.id
        where c.user_id = $1 and h.quantity = 0 and i.kind <> 'cash'
        group by h.id, h.account_id, i.name
        "#,
        user_id,
    )
    .fetch_all(pool);

    let flows_fut = sqlx::query!(
        r#"
        with user_accounts as materialized (
            select a.id, a.currency, account_trusts_booked_on(a.id) as trusts_booked_on
            from account a
            join connection c on c.id = a.connection_id
            where c.user_id = $1
        )
        select l.holding_id as "holding_id?",
               h.account_id as "account_id!",
               a.currency as "account_currency!",
               l.acquired_on as "day!",
               (l.side = 'buy') as "buy!",
               lot_cash_amount(l.side, l.quantity, l.unit_price, l.fee) as "native_amount!: PgDecimal"
        from lot l
        join holding h       on h.id = l.holding_id
        join user_accounts a on a.id = h.account_id
        join instrument i    on i.id = h.instrument_id
        where i.kind <> 'cash'
        union all
        select null::uuid as "holding_id?",
               t.account_id as "account_id!",
               a.currency as "account_currency!",
               txn_day(a.trusts_booked_on, t.booked_on, t.spent_on) as "day!",
               false as "buy!",
               t.amount as "native_amount!: PgDecimal"
        from transaction t
        join user_accounts a on a.id = t.account_id
        where t.type = 'dividend'
        "#,
        user_id,
    )
    .fetch_all(pool);

    let (fx_opt, sec_bases, sold_out, raw_flows) = tokio::try_join!(
        fx_fut,
        async { sec_bases_fut.await.map_err(CoreError::from) },
        async { sold_out_fut.await.map_err(CoreError::from) },
        async { flows_fut.await.map_err(CoreError::from) },
    )?;

    let fx = fx_opt.ok_or(CoreError::NotFound("unknown user"))?;
    let today = fx.today;
    let rep_rate_today = fx.rate_at(&fx.reporting_currency, today);

    let mut positions: Vec<Position> = Vec::with_capacity(sec_bases.len() + sold_out.len());
    for b in sec_bases {
        let qty = b.quantity.0;
        let (eq, basis, _) = basis_from_agg(
            qty,
            b.cost_basis.0,
            b.buy_cost.0,
            b.buy_qty.0,
            b.explained_now.0,
            b.explained_at.0,
        );
        let acct_rate = fx.rate_at(&b.account_currency, today);
        let uv = b
            .price
            .zip(b.price_currency.as_deref())
            .and_then(|(px, pc)| fx.rate_at(pc, today).map(|r| px.0 * r));
        let val = holding_valuation(
            qty,
            uv,
            b.snap_value.map(|v| v.0),
            Some(basis),
            acct_rate,
            rep_rate_today,
        );
        let value =
            fx_convert(val.value, Some(Decimal::ONE), rep_rate_today).unwrap_or(Decimal::ZERO);
        positions.push(Position {
            holding_id: b.holding_id,
            account_id: b.account_id,
            name: b.instrument_name,
            complete: (qty - eq).is_zero(),
            value,
            fx_missing: val.fx_missing,
        });
    }

    for r in sold_out {
        positions.push(Position {
            holding_id: r.holding_id,
            account_id: r.account_id,
            name: r.name,
            complete: r.explained.0.is_zero(),
            value: Decimal::ZERO,
            fx_missing: false,
        });
    }

    let mut flows = Vec::with_capacity(raw_flows.len());
    for r in raw_flows {
        let amount = fx.convert_to_reporting(r.native_amount.0, &r.account_currency, r.day);
        flows.push(CashFlow {
            holding_id: r.holding_id,
            account_id: r.account_id,
            day: r.day,
            amount,
            buy: r.buy,
        });
    }

    Ok(ReturnInputs {
        today,
        positions,
        flows,
    })
}
