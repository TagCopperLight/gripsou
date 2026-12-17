//! Derives past holding values from transactions. Every (holding, day) without a snapshot is filled by
//! walking quantity backward from the nearest later snapshot, so drift stays inside one gap. Days after
//! the last snapshot get nothing: there is no anchor.
//!
//! quantity(d) is the anchor's quantity minus every movement after d up to the anchor day.
//!
//! Every connection of a user starts on the same day, so new evidence on one can move the start of all:
//! writers rebuild with [`backfill_user`].

use chrono::NaiveDate;
use uuid::Uuid;

use crate::db::UserWriteTx;
use crate::error::CoreError;

/// Returns the number of derived rows written.
pub async fn backfill_user(tx: &mut UserWriteTx<'_>) -> Result<u64, CoreError> {
    let user_id = tx.user_id();
    let connections = sqlx::query_scalar!(
        "select id from connection where user_id = $1 order by id",
        user_id,
    )
    .fetch_all(&mut **tx)
    .await?;
    if connections.is_empty() {
        return Ok(0);
    }

    // One start day for all of the user's holdings, computed once across all connections.
    let bounds = sqlx::query!(
        r#"
        with today as (
            select user_today($1) as d
        )
        select (select d from today) as "today!",
               (least(
                   coalesce((select min(t.spent_on) from transaction t
                             join account a    on a.id = t.account_id
                             join connection c on c.id = a.connection_id
                             where c.user_id = $1),
                            (select d from today)),
                   coalesce((select min(hs.as_of) from holding_snapshot hs
                             join holding h    on h.id = hs.holding_id
                             join account a    on a.id = h.account_id
                             join connection c on c.id = a.connection_id
                             where c.user_id = $1),
                            (select d from today)),
                   coalesce((select min(l.acquired_on) from lot l
                             join holding h    on h.id = l.holding_id
                             join account a    on a.id = h.account_id
                             join connection c on c.id = a.connection_id
                             where c.user_id = $1),
                            (select d from today))
               ) - 1) as "start_day!"
        "#,
        user_id,
    )
    .fetch_one(&mut **tx)
    .await?;

    let mut written = 0;
    for connection_id in connections {
        written += backfill_connection(tx, connection_id, bounds.start_day, bounds.today).await?;
    }
    Ok(written)
}

/// Returns the number of derived rows written.
async fn backfill_connection(
    conn: &mut sqlx::PgConnection,
    connection_id: Uuid,
    start_day: NaiveDate,
    today: NaiveDate,
) -> Result<u64, CoreError> {
    sqlx::query!(
        r#"
        delete from holding_backfill hb
        using holding h
        join account a on a.id = h.account_id
        where hb.holding_id = h.id and a.connection_id = $1
        "#,
        connection_id,
    )
    .execute(&mut *conn)
    .await?;

    let written = sqlx::query!(
        r#"
        insert into holding_backfill (holding_id, as_of, quantity, value)
        with accts as materialized (
            select a.id, a.currency, account_trusts_booked_on(a.id) as trust_booked_on
            from account a
            where a.connection_id = $1
        ),
        scope as materialized (
            select h.id as holding_id, h.account_id, h.instrument_id,
                   i.kind = 'cash' as is_cash,
                   -- Last-resort value, in the account's currency. A cash line's cost basis is in its own currency, so it has none.
                   case when i.kind = 'cash' then 0 else h.cost_basis end as book_value,
                   i.currency = a.currency as is_account_currency,
                   a.trust_booked_on
            from holding h
            join accts a      on a.id = h.account_id
            join instrument i on i.id = h.instrument_id
        ),
        -- Cash lines whose account has hand-entered rows before the provider's history starts.
        prehistory as materialized (
            select s.holding_id, s.account_id, ps.day as provider_start
            from scope s
            cross join lateral (
                select min(txn_day(s.trust_booked_on, t.booked_on, t.spent_on)) as day
                from transaction t
                where t.account_id = s.account_id and t.external_id is not null
            ) ps
            where s.is_cash
              and s.is_account_currency
              and exists (
                  select 1 from transaction t
                  where t.account_id = s.account_id
                    and t.external_id is null
                    and txn_day(s.trust_booked_on, t.booked_on, t.spent_on) < ps.day
              )
        ),
        -- `materialized`: inlined, this aggregate runs once per derived row.
        moves as materialized (
          select holding_id, day, sum(delta) as delta from (
            -- Cash moves by amount on the day the balance moved (`booked_on`), since the walk anchors on balances.
            -- `amount` is in the account's currency, so a cash line in another currency is held flat.
            select s.holding_id, txn_day(s.trust_booked_on, t.booked_on, t.spent_on) as day,
                   sum(t.amount) as delta
            from scope s
            join transaction t on t.account_id = s.account_id
            where s.is_cash
              and s.is_account_currency
            group by s.holding_id, txn_day(s.trust_booked_on, t.booked_on, t.spent_on)

            union all

            -- Before the provider's history, a lot has no provider row as its cash leg, so it moves the cash line.
            -- Only where the user also entered cash rows then: lots entered for cost basis alone would drain cash.
            select p.holding_id, l.acquired_on as day,
                   sum(lot_cash_amount(l.side, l.quantity, l.unit_price, l.fee)) as delta
            from prehistory p
            join holding h    on h.account_id = p.account_id
            join instrument i on i.id = h.instrument_id
            join account a    on a.id = p.account_id
            join lot l        on l.holding_id = h.id
            where i.kind <> 'cash'
              and i.currency = a.currency
              and l.acquired_on < p.provider_start
            group by p.holding_id, l.acquired_on

            union all

            select l.holding_id, l.acquired_on as day,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as delta
            from scope s
            join lot l on l.holding_id = s.holding_id
            where not s.is_cash
            group by l.holding_id, l.acquired_on
          ) m
          group by holding_id, day
        ),
        days as (
            select s.holding_id, gs::date as as_of
            from scope s
            cross join lateral generate_series($2::date, $3::date, '1 day') gs
        ),
        -- Snapshot and movement days can lie after today, past the end of `days`.
        axis as materialized (
            select holding_id, as_of as day from days
            union
            select holding_id, day from moves
            union
            select hs.holding_id, hs.as_of
            from holding_snapshot hs
            join scope s on s.holding_id = hs.holding_id
        ),
        moves_after as materialized (
            select a.holding_id, a.day,
                   coalesce(sum(m.delta) over (
                       partition by a.holding_id
                       order by a.day desc
                       groups between unbounded preceding and 1 preceding
                   ), 0) as total
            from axis a
            left join moves m on m.holding_id = a.holding_id and m.day = a.day
        ),
        -- Read off `moves_after` rather than joined: a CTE has no statistics and the planner nested-looped the join.
        days_t as materialized (
            select ma.holding_id, ma.day as as_of, ma.total
            from moves_after ma
            where ma.day between $2::date and $3::date
        ),
        anchor_after as materialized (
            select ma.holding_id, ma.day, ma.total
            from moves_after ma
            join holding_snapshot hs
              on hs.holding_id = ma.holding_id and hs.as_of = ma.day
        ),
        -- Each snapshot anchors every non-snapshot day strictly between the previous snapshot and itself.
        snap_spans as materialized (
            select hs.holding_id,
                   lag(hs.as_of) over (partition by hs.holding_id order by hs.as_of) as prev_as_of,
                   hs.as_of as anchor_day,
                   hs.quantity as anchor_qty,
                   hs.value as anchor_value
            from holding_snapshot hs
            join scope s on s.holding_id = hs.holding_id
        ),
        gaps_raw as (
            select d.holding_id, d.as_of, d.total,
                   ss.anchor_day, ss.anchor_qty, ss.anchor_value
            from days_t d
            join snap_spans ss
              on ss.holding_id = d.holding_id
             and d.as_of < ss.anchor_day
             and (ss.prev_as_of is null or d.as_of > ss.prev_as_of)
        ),
        -- When the anchor snapshot holds a non-zero quantity it is already the earliest later valued
        -- snapshot; only zero-quantity stretches need a fallback search.
        gaps as (
            select g.holding_id, g.as_of, g.total, g.anchor_day, g.anchor_qty,
                   g.anchor_qty as unit_qty, g.anchor_value as unit_value
            from gaps_raw g
            where g.anchor_qty <> 0
            union all
            select g.holding_id, g.as_of, g.total, g.anchor_day, g.anchor_qty,
                   uv.quantity as unit_qty, uv.value as unit_value
            from gaps_raw g
            left join lateral (
                select coalesce(nxt.quantity, prv.quantity) as quantity,
                       coalesce(nxt.value,    prv.value)    as value
                from (select 1) _one
                left join lateral (
                    select hs.quantity, hs.value
                    from holding_snapshot hs
                    where hs.holding_id = g.holding_id
                      and hs.quantity <> 0
                      and hs.as_of > g.as_of
                    order by hs.as_of
                    limit 1
                ) nxt on true
                left join lateral (
                    select hs.quantity, hs.value
                    from holding_snapshot hs
                    where hs.holding_id = g.holding_id
                      and hs.quantity <> 0
                      and hs.as_of <= g.as_of
                    order by hs.as_of desc
                    limit 1
                ) prv on true
            ) uv on true
            where g.anchor_qty = 0
        ),
        walked as (
            select g.holding_id, g.as_of, g.anchor_day, s.is_cash, s.is_account_currency,
                   g.unit_qty, g.unit_value, s.book_value,
                   -- Σ(as_of, anchor_day] = Σ(> as_of) − Σ(> anchor_day).
                   g.anchor_qty - (g.total - aa.total) as quantity
            from gaps g
            join scope s on s.holding_id = g.holding_id
            join anchor_after aa
              on aa.holding_id = g.holding_id and aa.day = g.anchor_day
        ),
        -- A row missing from the ledger shifts a stretch by a constant, possibly below zero. Each stretch (days
        -- sharing an anchor) is raised by its own shortfall.
        lifted as (
            select w.*,
                   greatest(0, -min(w.quantity) over (
                       partition by w.holding_id, w.anchor_day
                   )) as lift
            from walked w
        )
        select w.holding_id, w.as_of, w.quantity + w.lift,
               -- `value` is only read for an instrument with no price or rate. Cash in the account's currency is worth
               -- its quantity; anything else carries the nearest valued snapshot's per-unit value (multiplied first, so
               -- an unchanged quantity gives the snapshot's value exactly), else its book value: zero would dip the
               -- chart and raise fx_missing.
               case
                   when w.is_cash and w.is_account_currency then w.quantity + w.lift
                   else coalesce(
                       (w.quantity + w.lift) * w.unit_value / nullif(w.unit_qty, 0),
                       w.book_value
                   )
               end
        from lifted w
        "#,
        connection_id,
        start_day,
        today,
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();

    Ok(written)
}
