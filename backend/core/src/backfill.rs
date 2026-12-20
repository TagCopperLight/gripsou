use std::cmp::Ordering;
use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::db::UserWriteTx;
use crate::error::CoreError;
use crate::pg_decimal::{PgDateVec, PgDecimal, PgDecimalVec};

struct ScopeRow {
    holding_id: Uuid,
    is_cash: bool,
    book_value: PgDecimal,
    is_account_currency: bool,
}

struct MoveGroupRow {
    holding_id: Uuid,
    days: PgDateVec,
    deltas: PgDecimalVec,
}

struct SnapGroupRow {
    holding_id: Uuid,
    days: PgDateVec,
    quantities: PgDecimalVec,
    values: PgDecimalVec,
}

struct ExistingGroupRow {
    holding_id: Uuid,
    days: PgDateVec,
    quantities: PgDecimalVec,
    values: PgDecimalVec,
}

pub async fn backfill_user(tx: &mut UserWriteTx<'_>) -> Result<u64, CoreError> {
    let user_id = tx.user_id();

    let scope = sqlx::query_as!(
        ScopeRow,
        r#"
        select h.id as "holding_id!",
               (i.kind = 'cash') as "is_cash!",
               case when i.kind = 'cash' then 0 else h.cost_basis end as "book_value!: PgDecimal",
               (i.currency = a.currency) as "is_account_currency!"
        from holding h
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        join instrument i on i.id = h.instrument_id
        where c.user_id = $1
        order by h.id
        "#,
        user_id,
    )
    .fetch_all(&mut **tx)
    .await?;

    if scope.is_empty() {
        return Ok(0);
    }

    let holding_ids: Vec<Uuid> = scope.iter().map(|s| s.holding_id).collect();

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
                             where hs.holding_id = any($2)),
                            (select d from today)),
                   coalesce((select min(l.acquired_on) from lot l
                             where l.holding_id = any($2)),
                            (select d from today))
               ) - 1) as "start_day!"
        "#,
        user_id,
        &holding_ids,
    )
    .fetch_one(&mut **tx)
    .await?;

    let move_groups = sqlx::query_as!(
        MoveGroupRow,
        r#"
        with accts as materialized (
            select a.id, a.currency, account_trusts_booked_on(a.id) as trust_booked_on
            from account a
            join connection c on c.id = a.connection_id
            where c.user_id = $1
        ),
        scope as materialized (
            select h.id as holding_id, h.account_id,
                   i.kind = 'cash' as is_cash,
                   i.currency = a.currency as is_account_currency,
                   a.trust_booked_on
            from holding h
            join accts a      on a.id = h.account_id
            join instrument i on i.id = h.instrument_id
        ),
        manual_accts as materialized (
            select distinct t.account_id
            from transaction t
            join accts a on a.id = t.account_id
            where t.external_id is null
        ),
        prehistory as materialized (
            select s.holding_id, s.account_id, ps.day as provider_start
            from scope s
            join manual_accts ma on ma.account_id = s.account_id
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
        daily as (
            select holding_id, day, sum(delta) as delta
            from (
                select s.holding_id,
                       txn_day(s.trust_booked_on, t.booked_on, t.spent_on) as day,
                       sum(t.amount) as delta
                from scope s
                join transaction t on t.account_id = s.account_id
                where s.is_cash
                  and s.is_account_currency
                group by s.holding_id, txn_day(s.trust_booked_on, t.booked_on, t.spent_on)

                union all

                select p.holding_id,
                       l.acquired_on as day,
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

                select l.holding_id,
                       l.acquired_on as day,
                       sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as delta
                from scope s
                join lot l on l.holding_id = s.holding_id
                where not s.is_cash
                group by l.holding_id, l.acquired_on
            ) m
            group by holding_id, day
        )
        select holding_id as "holding_id!",
               array_agg(day) as "days!: PgDateVec",
               array_agg(delta) as "deltas!: PgDecimalVec"
        from (
            select holding_id, day, delta
            from daily
            order by holding_id, day
        ) s
        group by holding_id
        "#,
        user_id,
    )
    .fetch_all(&mut **tx)
    .await?;

    let snap_groups = sqlx::query_as!(
        SnapGroupRow,
        r#"
        select holding_id as "holding_id!",
               array_agg(as_of) as "days!: PgDateVec",
               array_agg(quantity) as "quantities!: PgDecimalVec",
               array_agg(value) as "values!: PgDecimalVec"
        from (
            select hs.holding_id, hs.as_of, hs.quantity, hs.value
            from holding_snapshot hs
            where hs.holding_id = any($1)
            order by hs.holding_id, hs.as_of
        ) s
        group by holding_id
        "#,
        &holding_ids,
    )
    .fetch_all(&mut **tx)
    .await?;

    let existing_groups = sqlx::query_as!(
        ExistingGroupRow,
        r#"
        select holding_id as "holding_id!",
               array_agg(as_of) as "days!: PgDateVec",
               array_agg(quantity) as "quantities!: PgDecimalVec",
               array_agg(value) as "values!: PgDecimalVec"
        from (
            select hb.holding_id, hb.as_of, hb.quantity, hb.value
            from holding_backfill hb
            where hb.holding_id = any($1)
            order by hb.holding_id, hb.as_of
        ) s
        group by holding_id
        "#,
        &holding_ids,
    )
    .fetch_all(&mut **tx)
    .await?;

    type HoldingSeries = (Vec<NaiveDate>, Vec<Decimal>, Vec<Decimal>);
    let moves_map: HashMap<Uuid, (Vec<NaiveDate>, Vec<Decimal>)> = move_groups
        .into_iter()
        .map(|g| (g.holding_id, (g.days.0, g.deltas.0)))
        .collect();
    let snaps_map: HashMap<Uuid, HoldingSeries> = snap_groups
        .into_iter()
        .map(|g| (g.holding_id, (g.days.0, g.quantities.0, g.values.0)))
        .collect();
    let mut existing_map: HashMap<Uuid, HoldingSeries> = existing_groups
        .into_iter()
        .map(|g| (g.holding_id, (g.days.0, g.quantities.0, g.values.0)))
        .collect();

    let mut total: u64 = 0;
    let mut span_buf: Vec<(NaiveDate, Decimal)> = Vec::new();
    let mut nonzero_snaps: Vec<(NaiveDate, Decimal, Decimal)> = Vec::new();
    let mut holding_rows: Vec<(NaiveDate, Decimal, Decimal)> = Vec::new();

    let mut clear_hids: Vec<Uuid> = Vec::new();
    let mut del_hids: Vec<Uuid> = Vec::new();
    let mut del_days: Vec<NaiveDate> = Vec::new();
    let mut up_hids: Vec<Uuid> = Vec::new();
    let mut up_days: Vec<NaiveDate> = Vec::new();
    let mut up_qtys: Vec<Decimal> = Vec::new();
    let mut up_vals: Vec<Decimal> = Vec::new();

    for h in &scope {
        let (m_days, m_deltas): (&[NaiveDate], &[Decimal]) = moves_map
            .get(&h.holding_id)
            .map(|(d, v)| (d.as_slice(), v.as_slice()))
            .unwrap_or((&[], &[]));
        let (s_days, s_qtys, s_vals): (&[NaiveDate], &[Decimal], &[Decimal]) = snaps_map
            .get(&h.holding_id)
            .map(|(d, q, v)| (d.as_slice(), q.as_slice(), v.as_slice()))
            .unwrap_or((&[], &[], &[]));

        holding_rows.clear();
        compute_holding_backfill(
            h,
            m_days,
            m_deltas,
            s_days,
            s_qtys,
            s_vals,
            bounds.start_day,
            bounds.today,
            &mut span_buf,
            &mut nonzero_snaps,
            &mut holding_rows,
        );
        total += holding_rows.len() as u64;

        let existing = existing_map.remove(&h.holding_id);
        if holding_rows.is_empty() {
            if existing.is_some() {
                clear_hids.push(h.holding_id);
            }
            continue;
        }

        match existing {
            None => {
                up_hids.reserve(holding_rows.len());
                up_days.reserve(holding_rows.len());
                up_qtys.reserve(holding_rows.len());
                up_vals.reserve(holding_rows.len());
                for &(day, qty, val) in &holding_rows {
                    up_hids.push(h.holding_id);
                    up_days.push(day);
                    up_qtys.push(qty);
                    up_vals.push(val);
                }
            }
            Some((e_days, e_qtys, e_vals)) => {
                let mut i = 0usize;
                let mut j = 0usize;
                while i < e_days.len() && j < holding_rows.len() {
                    let (c_day, c_qty, c_val) = holding_rows[j];
                    match e_days[i].cmp(&c_day) {
                        Ordering::Less => {
                            del_hids.push(h.holding_id);
                            del_days.push(e_days[i]);
                            i += 1;
                        }
                        Ordering::Greater => {
                            up_hids.push(h.holding_id);
                            up_days.push(c_day);
                            up_qtys.push(c_qty);
                            up_vals.push(c_val);
                            j += 1;
                        }
                        Ordering::Equal => {
                            if e_qtys[i] != c_qty || e_vals[i] != c_val {
                                up_hids.push(h.holding_id);
                                up_days.push(c_day);
                                up_qtys.push(c_qty);
                                up_vals.push(c_val);
                            }
                            i += 1;
                            j += 1;
                        }
                    }
                }
                while i < e_days.len() {
                    del_hids.push(h.holding_id);
                    del_days.push(e_days[i]);
                    i += 1;
                }
                while j < holding_rows.len() {
                    let (c_day, c_qty, c_val) = holding_rows[j];
                    up_hids.push(h.holding_id);
                    up_days.push(c_day);
                    up_qtys.push(c_qty);
                    up_vals.push(c_val);
                    j += 1;
                }
            }
        }
    }

    if !clear_hids.is_empty() {
        sqlx::query!(
            "delete from holding_backfill where holding_id = any($1)",
            &clear_hids,
        )
        .execute(&mut **tx)
        .await?;
    }

    if !del_hids.is_empty() {
        sqlx::query!(
            r#"
            delete from holding_backfill hb
            using unnest($1::uuid[], $2::date[]) as u(holding_id, as_of)
            where hb.holding_id = u.holding_id
              and hb.as_of = u.as_of
            "#,
            &del_hids,
            &del_days,
        )
        .execute(&mut **tx)
        .await?;
    }

    if !up_hids.is_empty() {
        sqlx::query!(
            r#"
            insert into holding_backfill (holding_id, as_of, quantity, value)
            select u.holding_id, u.as_of, u.quantity, u.value
            from unnest($1::uuid[], $2::date[], $3::numeric[], $4::numeric[])
                 as u(holding_id, as_of, quantity, value)
            on conflict (holding_id, as_of)
            do update set
                quantity = excluded.quantity,
                value = excluded.value
            "#,
            &up_hids,
            &up_days,
            &up_qtys,
            &up_vals,
        )
        .execute(&mut **tx)
        .await?;
    }

    Ok(total)
}

#[allow(clippy::too_many_arguments)]
fn compute_holding_backfill(
    h: &ScopeRow,
    m_days: &[NaiveDate],
    m_deltas: &[Decimal],
    s_days: &[NaiveDate],
    s_qtys: &[Decimal],
    s_vals: &[Decimal],
    start_day: NaiveDate,
    today: NaiveDate,
    span_buf: &mut Vec<(NaiveDate, Decimal)>,
    nonzero_snaps: &mut Vec<(NaiveDate, Decimal, Decimal)>,
    out: &mut Vec<(NaiveDate, Decimal, Decimal)>,
) {
    if s_days.is_empty() {
        return;
    }

    nonzero_snaps.clear();
    let has_zero_anchor = s_qtys.iter().any(|q| q.is_zero());
    if has_zero_anchor && !(h.is_cash && h.is_account_currency) {
        for idx in 0..s_days.len() {
            if !s_qtys[idx].is_zero() {
                nonzero_snaps.push((s_days[idx], s_qtys[idx], s_vals[idx]));
            }
        }
    }

    let mut prev_snap: Option<NaiveDate> = None;
    for s_idx in 0..s_days.len() {
        let anchor_day = s_days[s_idx];
        let anchor_qty = s_qtys[s_idx];
        let anchor_val = s_vals[s_idx];
        let lo = match prev_snap {
            Some(p) => match p.succ_opt() {
                Some(next) => start_day.max(next),
                None => {
                    prev_snap = Some(anchor_day);
                    continue;
                }
            },
            None => start_day,
        };
        let hi = match anchor_day.pred_opt() {
            Some(prev) => today.min(prev),
            None => {
                prev_snap = Some(anchor_day);
                continue;
            }
        };
        prev_snap = Some(anchor_day);
        if lo > hi {
            continue;
        }

        let mut m_pos = m_days.partition_point(|d| *d <= anchor_day);
        let mut qty = anchor_qty;
        while m_pos > 0 && m_days[m_pos - 1] > hi {
            m_pos -= 1;
            qty -= m_deltas[m_pos];
        }

        let span_len = (hi - lo).num_days() as usize + 1;
        span_buf.clear();
        span_buf.reserve(span_len);
        let mut min_qty = qty;
        let mut d = hi;
        loop {
            span_buf.push((d, qty));
            if qty < min_qty {
                min_qty = qty;
            }
            if d == lo {
                break;
            }
            if m_pos > 0 && m_days[m_pos - 1] == d {
                m_pos -= 1;
                qty -= m_deltas[m_pos];
            }
            d = d.pred_opt().expect("date within range");
        }

        let lift = if min_qty.is_sign_negative() {
            -min_qty
        } else {
            Decimal::ZERO
        };

        out.reserve(span_buf.len());
        for &(day, raw_qty) in span_buf.iter().rev() {
            let lifted_qty = raw_qty + lift;
            let value = if h.is_cash && h.is_account_currency {
                lifted_qty
            } else {
                let unit = if !anchor_qty.is_zero() {
                    Some((anchor_qty, anchor_val))
                } else {
                    nearest_nonzero_snap(nonzero_snaps, day)
                };
                match unit {
                    Some((uq, uv)) if !uq.is_zero() => (lifted_qty * uv) / uq,
                    _ => h.book_value.0,
                }
            };
            out.push((day, lifted_qty, value));
        }
    }
}

fn nearest_nonzero_snap(
    nonzero: &[(NaiveDate, Decimal, Decimal)],
    day: NaiveDate,
) -> Option<(Decimal, Decimal)> {
    if nonzero.is_empty() {
        return None;
    }
    let idx = nonzero.partition_point(|(d, _, _)| *d <= day);
    if idx < nonzero.len() {
        Some((nonzero[idx].1, nonzero[idx].2))
    } else if idx > 0 {
        Some((nonzero[idx - 1].1, nonzero[idx - 1].2))
    } else {
        None
    }
}
