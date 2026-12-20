use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::error::CoreError;
use crate::pg_decimal::{PgCurrencyVec, PgDecimal, PgDecimalVec, PgTimestampVec};
use crate::valuation::{self, LotSchedule, basis_from_agg, fx_convert, holding_valuation};

pub struct NetWorthRow {
    pub as_of: NaiveDate,
    pub net_worth: Option<Decimal>,
    pub invested: Option<Decimal>,
    pub fx_missing: bool,
}

pub async fn net_worth_series(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<NetWorthRow>, CoreError> {
    let computed = valuation::evaluate_user_series(pool, user_id, from, to).await?;
    let n_acct = computed.accounts.len();
    if n_acct == 0 {
        return Ok(Vec::new());
    }
    let mut rows = Vec::with_capacity(computed.days.len());

    for (di, &as_of) in computed.days.iter().enumerate() {
        let slice = &computed.per_day_account[di * n_acct..(di + 1) * n_acct];
        let rep_rate = computed.rep_rates[di];
        let mut any_account = false;
        let mut nw_sum: Option<Decimal> = None;
        let mut inv_sum: Option<Decimal> = None;
        let mut fx_missing = false;

        for agg in slice {
            if !agg.has_any {
                continue;
            }
            any_account = true;
            fx_missing |= agg.fx_missing;
            if let Some(v) = fx_convert(agg.value_pivot, Some(Decimal::ONE), rep_rate) {
                nw_sum = Some(nw_sum.unwrap_or(Decimal::ZERO) + v);
            }
            if let Some(i) = fx_convert(agg.invested_pivot, Some(Decimal::ONE), rep_rate) {
                inv_sum = Some(inv_sum.unwrap_or(Decimal::ZERO) + i);
            }
        }

        if any_account {
            rows.push(NetWorthRow {
                as_of,
                net_worth: nw_sum,
                invested: inv_sum,
                fx_missing,
            });
        }
    }

    Ok(rows)
}

pub struct HoldingRow {
    pub holding_id: Uuid,
    pub symbol: Option<String>,
    pub instrument_name: String,
    pub kind: String,
    pub instrument_isin: Option<String>,
    pub instrument_symbol: Option<String>,
    pub currency: String,
    pub price_currency: Option<String>,
    pub account_currency: String,
    pub account_id: Uuid,
    pub account_name: String,
    pub account_color: String,
    pub type_key: String,
    pub quantity: Decimal,
    pub price: Option<Decimal>,
    pub spark: Vec<Decimal>,
    pub composition: Option<crate::dto::Composition>,
    pub value: Decimal,
    pub invested: Decimal,
    pub invested_native: Decimal,
    pub fx_missing: bool,
    pub unexplained_quantity: Decimal,
    pub mean_price: Decimal,
}

impl HoldingRow {
    pub fn display_kind(&self) -> &str {
        display_kind(&self.kind, self.composition.is_some())
    }

    fn is_cash(&self) -> bool {
        self.kind == "cash"
    }

    pub fn unit_price(&self) -> Decimal {
        if self.is_cash() {
            Decimal::ONE
        } else {
            self.price.unwrap_or(Decimal::ZERO)
        }
    }

    pub fn unit_price_currency(&self) -> &str {
        match &self.price_currency {
            Some(c) if !self.is_cash() => c,
            _ => &self.currency,
        }
    }

    pub fn value_native(&self) -> Option<Decimal> {
        (self.is_cash() || self.price.is_some()).then(|| self.quantity * self.unit_price())
    }

    pub fn spark(&self) -> Option<&[Decimal]> {
        (!self.is_cash() && !self.spark.is_empty()).then_some(self.spark.as_slice())
    }
}

fn display_kind(kind: &str, has_composition: bool) -> &str {
    match (kind, has_composition) {
        ("equity", true) => "etf",
        _ => kind,
    }
}

pub async fn holdings(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Vec<HoldingRow>, CoreError> {
    let fx_fut = valuation::load_today_fx(pool, user_id);

    let bases_fut = sqlx::query!(
        r#"
        with today as materialized (select user_today($1) as d)
        select h.id            as "holding_id!",
               coalesce(
                   i.symbol,
                   case when i.kind <> 'cash' then i.meta->>'yahoo_symbol' end
               )               as "symbol",
               i.name          as "instrument_name!",
               i.kind          as "kind!",
               i.isin,
               i.symbol        as "raw_symbol",
               i.meta->'composition' as "composition?",
               i.currency      as "currency!",
               a.currency      as "account_currency!",
               i.id            as "instrument_id!",
               a.id            as "account_id!",
               a.name          as "account_name!",
               a.color         as "account_color",
               a.type_key      as "type_key!",
               h.quantity      as "quantity!: PgDecimal",
               h.cost_basis    as "cost_basis!: PgDecimal",
               px.unit_price   as "price?: PgDecimal",
               px.currency     as "price_currency?",
               snap.value      as "snap_value?: PgDecimal",
               cp.quantity     as "cash_point_qty?: PgDecimal",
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
            where i.kind <> 'cash'
              and p.instrument_id = i.id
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
            select q.quantity
            from (
                (select hs.as_of, hs.quantity from holding_snapshot hs
                 where i.kind = 'cash' and hs.holding_id = h.id and hs.as_of <= t.d
                 order by hs.as_of desc limit 1)
                union all
                (select hb.as_of, hb.quantity from holding_backfill hb
                 where i.kind = 'cash' and hb.holding_id = h.id and hb.as_of <= t.d
                 order by hb.as_of desc limit 1)
            ) q
            order by q.as_of desc
            limit 1
        ) cp on true
        left join lateral (
            select sum(l.quantity * l.unit_price + l.fee) filter (where l.side = 'buy') as buy_cost,
                   sum(l.quantity) filter (where l.side = 'buy') as buy_qty,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as explained_now,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) filter (where l.acquired_on <= t.d) as explained_at
            from lot l
            where i.kind <> 'cash' and l.holding_id = h.id
        ) la on true
        where c.user_id = $1 and h.quantity <> 0
        order by h.id
        "#,
        user_id,
    )
    .fetch_all(pool);

    let sparks_fut = sqlx::query!(
        r#"
        select p.instrument_id as "instrument_id!",
               array_agg(p.unit_price order by p.ts) as "prices!: PgDecimalVec"
        from price p
        where p.instrument_id in (
            select distinct h.instrument_id
            from holding h
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            join instrument i on i.id = h.instrument_id
            where c.user_id = $1 and h.quantity <> 0 and i.kind <> 'cash'
        )
          and p.ts >= now() - interval '30 days'
        group by p.instrument_id
        "#,
        user_id,
    )
    .fetch_all(pool);

    let (fx, bases, spark_rows) = tokio::try_join!(
        fx_fut,
        async { bases_fut.await.map_err(CoreError::from) },
        async { sparks_fut.await.map_err(CoreError::from) },
    )?;

    if bases.is_empty() {
        return Ok(Vec::new());
    }

    let mut sparks: HashMap<Uuid, Vec<Decimal>> = HashMap::with_capacity(spark_rows.len());
    for r in spark_rows {
        sparks.insert(r.instrument_id, r.prices.0);
    }

    let rep_rate = fx.rate(&fx.reporting_currency);
    let mut out = Vec::with_capacity(bases.len());

    for b in bases {
        let qty = b.quantity.0;
        let cost_basis = b.cost_basis.0;
        let is_cash = b.kind == "cash";
        let acct_rate = fx.rate(&b.account_currency);

        let (basis, explained_qty, mean_price_opt) = if is_cash {
            let cb = b.cash_point_qty.map(|q| q.0).unwrap_or(cost_basis);
            (cb, Decimal::ZERO, None)
        } else {
            let (eq, bas, mp) = basis_from_agg(
                qty,
                cost_basis,
                b.buy_cost.0,
                b.buy_qty.0,
                b.explained_now.0,
                b.explained_at.0,
            );
            (bas, eq, mp)
        };

        let unit_value = if is_cash {
            fx.rate(&b.currency)
        } else {
            b.price
                .zip(b.price_currency.as_deref())
                .and_then(|(px, pc)| fx.rate(pc).map(|r| px.0 * r))
        };

        let val = holding_valuation(
            qty,
            unit_value,
            b.snap_value.map(|v| v.0),
            Some(basis),
            acct_rate,
            rep_rate,
        );
        let value = fx_convert(val.value, Some(Decimal::ONE), rep_rate).unwrap_or(Decimal::ZERO);
        let invested =
            fx_convert(val.invested, Some(Decimal::ONE), rep_rate).unwrap_or(Decimal::ZERO);

        let mean_price = match mean_price_opt {
            Some(mp) if !mp.is_zero() => mp,
            _ => {
                if qty.is_zero() {
                    Decimal::ZERO
                } else {
                    basis / qty
                }
            }
        };
        let unexplained_quantity = if is_cash {
            Decimal::ZERO
        } else {
            qty - explained_qty
        };
        let spark = if is_cash {
            Vec::new()
        } else {
            sparks.get(&b.instrument_id).cloned().unwrap_or_default()
        };

        out.push(HoldingRow {
            holding_id: b.holding_id,
            symbol: b.symbol,
            instrument_name: b.instrument_name,
            kind: b.kind,
            instrument_isin: b.isin,
            instrument_symbol: b.raw_symbol,
            currency: b.currency,
            price_currency: b.price_currency,
            account_currency: b.account_currency,
            account_id: b.account_id,
            account_name: b.account_name,
            account_color: b.account_color,
            type_key: b.type_key,
            quantity: qty,
            price: b.price.map(|p| p.0),
            spark,
            composition: b.composition.and_then(|v| serde_json::from_value(v).ok()),
            value,
            invested,
            invested_native: basis,
            fx_missing: val.fx_missing,
            unexplained_quantity,
            mean_price,
        });
    }
    Ok(out)
}

pub struct SecurityPositionRow {
    pub holding_id: Uuid,
    pub account_id: Uuid,
    pub instrument_name: String,
    pub value: Decimal,
    pub fx_missing: bool,
    pub unexplained_quantity: Decimal,
}

pub async fn security_positions(
    pool: &sqlx::PgPool,
    user_id: Uuid,
) -> Result<Vec<SecurityPositionRow>, CoreError> {
    let fx_fut = valuation::load_today_fx(pool, user_id);

    let bases_fut = sqlx::query!(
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

    let (fx, bases) =
        tokio::try_join!(fx_fut, async { bases_fut.await.map_err(CoreError::from) },)?;

    if bases.is_empty() {
        return Ok(Vec::new());
    }

    let rep_rate = fx.rate(&fx.reporting_currency);
    let mut out = Vec::with_capacity(bases.len());
    for b in bases {
        let qty = b.quantity.0;
        let (eq, basis, _) = basis_from_agg(
            qty,
            b.cost_basis.0,
            b.buy_cost.0,
            b.buy_qty.0,
            b.explained_now.0,
            b.explained_at.0,
        );
        let acct_rate = fx.rate(&b.account_currency);
        let uv = b
            .price
            .zip(b.price_currency.as_deref())
            .and_then(|(px, pc)| fx.rate(pc).map(|r| px.0 * r));
        let val = holding_valuation(
            qty,
            uv,
            b.snap_value.map(|v| v.0),
            Some(basis),
            acct_rate,
            rep_rate,
        );
        let value = fx_convert(val.value, Some(Decimal::ONE), rep_rate).unwrap_or(Decimal::ZERO);
        out.push(SecurityPositionRow {
            holding_id: b.holding_id,
            account_id: b.account_id,
            instrument_name: b.instrument_name,
            value,
            fx_missing: val.fx_missing,
            unexplained_quantity: qty - eq,
        });
    }
    Ok(out)
}

pub struct AccountMetaRow {
    pub account_id: Uuid,
    pub name: String,
    pub color: String,
    pub institution_name: Option<String>,
    pub provider_key: String,
}

pub async fn valued_account_meta(
    pool: &sqlx::PgPool,
    user_id: Uuid,
) -> Result<Vec<AccountMetaRow>, CoreError> {
    let rows = sqlx::query_as!(
        AccountMetaRow,
        r#"
        select a.id as "account_id!",
               a.name as "name!",
               a.color,
               c.institution_name,
               c.provider_key
        from account a
        join connection c on c.id = a.connection_id
        where c.user_id = $1
          and exists (
              select 1 from holding h
              where h.account_id = a.id
                and (
                    exists (select 1 from holding_snapshot hs where hs.holding_id = h.id and hs.as_of <= user_today($1))
                    or exists (select 1 from holding_backfill hb where hb.holding_id = h.id and hb.as_of <= user_today($1))
                )
          )
        "#,
        user_id,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub struct PricePointRow {
    pub ts: DateTime<Utc>,
    pub unit_price: Decimal,
    pub account_price: Option<Decimal>,
    pub reporting_price: Option<Decimal>,
    pub qty: Option<Decimal>,
    pub invested: Option<Decimal>,
    pub reporting_invested: Option<Decimal>,
}

pub async fn holding_prices(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    holding_id: Uuid,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<PricePointRow>, CoreError> {
    let fx_fut = valuation::load_fx_table(
        pool,
        user_id,
        Some(from.date_naive()),
        Some(to.date_naive()),
    );

    let meta_fut = sqlx::query!(
        r#"
        select h.instrument_id as "instrument_id!",
               h.quantity      as "quantity!: PgDecimal",
               h.cost_basis    as "cost_basis!: PgDecimal",
               a.currency      as "acct_currency!",
               u.currency      as "rep_currency!"
        from holding h
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        join users u      on u.id = c.user_id
        where h.id = $1 and c.user_id = $2
        "#,
        holding_id,
        user_id,
    )
    .fetch_optional(pool);

    let pts_fut = sqlx::query!(
        r#"
        select array_agg(ts)         as "ts?: PgTimestampVec",
               array_agg(unit_price) as "unit_prices?: PgDecimalVec",
               array_agg(currency)   as "currencies?: PgCurrencyVec"
        from (
            select p.ts, p.unit_price, p.currency
            from price p
            join holding h    on h.instrument_id = p.instrument_id
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where h.id = $1 and c.user_id = $4 and p.ts between $2 and $3
            order by p.ts
        ) s
        "#,
        holding_id,
        from,
        to,
        user_id,
    )
    .fetch_one(pool);

    let lots_fut = sqlx::query!(
        r#"
        select l.acquired_on    as "acquired_on!",
               (l.side = 'buy') as "is_buy!",
               l.quantity       as "quantity!: PgDecimal",
               l.unit_price     as "unit_price!: PgDecimal",
               l.fee            as "fee!: PgDecimal"
        from lot l
        where l.holding_id = $1
        order by l.acquired_on
        "#,
        holding_id,
    )
    .fetch_all(pool);

    let (fx_opt, meta_opt, pts_agg, lot_rows) = tokio::try_join!(
        fx_fut,
        async { meta_fut.await.map_err(CoreError::from) },
        async { pts_fut.await.map_err(CoreError::from) },
        async { lots_fut.await.map_err(CoreError::from) },
    )?;

    let Some(meta) = meta_opt else {
        return Err(CoreError::NotFound("unknown holding"));
    };
    let (Some(ts_vec), Some(px_vec), Some(cur_vec)) =
        (pts_agg.ts, pts_agg.unit_prices, pts_agg.currencies)
    else {
        return Ok(Vec::new());
    };
    let n_pts = ts_vec.0.len();
    if n_pts == 0 {
        return Ok(Vec::new());
    }

    let mut days: Vec<NaiveDate> = Vec::with_capacity(n_pts);
    for ts in &ts_vec.0 {
        let d = ts.date_naive();
        if days.last() != Some(&d) {
            days.push(d);
        }
    }

    let raw_lots: Vec<(NaiveDate, bool, Decimal, Decimal, Decimal)> = lot_rows
        .into_iter()
        .map(|r| {
            (
                r.acquired_on,
                r.is_buy,
                r.quantity.0,
                r.unit_price.0,
                r.fee.0,
            )
        })
        .collect();
    let first_lot_day = raw_lots.first().map(|l| l.0);
    let sched = LotSchedule::build(meta.quantity.0, meta.cost_basis.0, &raw_lots);

    let mut day_eq = vec![Decimal::ZERO; days.len()];
    let mut day_basis = vec![Decimal::ZERO; days.len()];
    sched.eval_sorted_days_full(&days, &mut day_eq, &mut day_basis);

    let mut out = Vec::with_capacity(n_pts);
    let mut d_idx = 0usize;

    let fx = fx_opt.as_ref();
    let all_base = fx.is_some_and(|t| {
        t.base_currency.as_deref() == Some(meta.acct_currency.as_str())
            && t.base_currency.as_deref() == Some(meta.rep_currency.as_str())
            && cur_vec
                .dict
                .iter()
                .all(|c| t.base_currency.as_deref() == Some(c.as_str()))
    });

    if all_base {
        for (&ts, &px) in ts_vec.0.iter().zip(&px_vec.0) {
            let p_day = ts.date_naive();
            while d_idx + 1 < days.len() && days[d_idx] < p_day {
                d_idx += 1;
            }
            let (qty, invested, reporting_invested) = match first_lot_day {
                None => {
                    let inv = day_basis[d_idx];
                    (Some(meta.quantity.0), Some(inv), Some(inv))
                }
                Some(first) if p_day >= first => {
                    let inv = day_basis[d_idx];
                    (Some(day_eq[d_idx]), Some(inv), Some(inv))
                }
                Some(_) => (None, None, None),
            };
            out.push(PricePointRow {
                ts,
                unit_price: px,
                account_price: Some(px),
                reporting_price: Some(px),
                qty,
                invested,
                reporting_invested,
            });
        }
        return Ok(out);
    }

    for ((&ts, &px), &cid) in ts_vec.0.iter().zip(&px_vec.0).zip(&cur_vec.ids) {
        let p_day = ts.date_naive();
        while d_idx + 1 < days.len() && days[d_idx] < p_day {
            d_idx += 1;
        }
        let quote_cur = cur_vec.dict[cid as usize].as_str();
        let q_rate = fx.and_then(|t| t.rate_at(quote_cur, p_day));
        let ac_rate = fx.and_then(|t| t.rate_at(&meta.acct_currency, p_day));
        let rp_rate = fx.and_then(|t| t.rate_at(&meta.rep_currency, p_day));
        let account_price = fx_convert(px, q_rate, ac_rate);
        let reporting_price = fx_convert(px, q_rate, rp_rate);

        let (qty, invested, reporting_invested) = match first_lot_day {
            None => {
                let inv = day_basis[d_idx];
                (
                    Some(meta.quantity.0),
                    Some(inv),
                    fx_convert(inv, ac_rate, rp_rate),
                )
            }
            Some(first) if p_day >= first => {
                let inv = day_basis[d_idx];
                (
                    Some(day_eq[d_idx]),
                    Some(inv),
                    fx_convert(inv, ac_rate, rp_rate),
                )
            }
            Some(_) => (None, None, None),
        };

        out.push(PricePointRow {
            ts,
            unit_price: px,
            account_price,
            reporting_price,
            qty,
            invested,
            reporting_invested,
        });
    }

    Ok(out)
}

pub struct AccountRow {
    pub account_id: Uuid,
    pub connection_id: Uuid,
    pub name: String,
    pub color: String,
    pub type_key: String,
    pub value: Decimal,
    pub currency: String,
    pub value_native: Option<Decimal>,
    pub fx_missing: bool,
    pub last_sync_at: Option<DateTime<Utc>>,
    pub institution_key: Option<String>,
    pub institution_name: Option<String>,
    pub provider_key: String,
}

pub async fn accounts(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Vec<AccountRow>, CoreError> {
    let fx_fut = valuation::load_today_fx(pool, user_id);

    let acct_fut = sqlx::query!(
        r#"
        select a.id          as "account_id!",
               c.id          as "connection_id!",
               a.name        as "name!",
               a.color,
               a.type_key    as "type_key!",
               a.currency    as "currency!",
               c.last_sync_at,
               c.institution_key,
               c.institution_name,
               c.provider_key
        from account a
        join connection c on c.id = a.connection_id
        where c.user_id = $1
        "#,
        user_id,
    )
    .fetch_all(pool);

    let holdings_fut = sqlx::query!(
        r#"
        with today as materialized (select user_today($1) as d)
        select h.account_id   as "account_id!",
               a.currency     as "account_currency!",
               (i.kind = 'cash') as "is_cash!",
               i.currency     as "inst_currency!",
               h.quantity     as "held_quantity!: PgDecimal",
               h.cost_basis   as "cost_basis!: PgDecimal",
               pt.quantity    as "pt_qty?: PgDecimal",
               pt.value       as "pt_value?: PgDecimal",
               px.unit_price  as "price?: PgDecimal",
               px.currency    as "price_currency?",
               coalesce(la.buy_cost, 0)      as "buy_cost!: PgDecimal",
               coalesce(la.buy_qty, 0)       as "buy_qty!: PgDecimal",
               coalesce(la.explained_now, 0) as "explained_now!: PgDecimal",
               coalesce(la.explained_at, 0)  as "explained_at!: PgDecimal"
        from holding h
        cross join today t
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        join instrument i on i.id = h.instrument_id
        left join lateral (
            select q.quantity, q.value
            from (
                (select hs.as_of, hs.quantity, hs.value from holding_snapshot hs
                 where hs.holding_id = h.id and hs.as_of <= t.d
                 order by hs.as_of desc limit 1)
                union all
                (select hb.as_of, hb.quantity, hb.value from holding_backfill hb
                 where hb.holding_id = h.id and hb.as_of <= t.d
                 order by hb.as_of desc limit 1)
            ) q
            order by q.as_of desc
            limit 1
        ) pt on true
        left join lateral (
            select p.unit_price, p.currency
            from price p
            where i.kind <> 'cash'
              and p.instrument_id = i.id
              and p.ts < ((t.d + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) px on true
        left join lateral (
            select sum(l.quantity * l.unit_price + l.fee) filter (where l.side = 'buy') as buy_cost,
                   sum(l.quantity) filter (where l.side = 'buy') as buy_qty,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as explained_now,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) filter (where l.acquired_on <= t.d) as explained_at
            from lot l
            where i.kind <> 'cash' and l.holding_id = h.id
        ) la on true
        where c.user_id = $1
        "#,
        user_id,
    )
    .fetch_all(pool);

    let (fx, acct_rows, holding_rows) = tokio::try_join!(
        fx_fut,
        async { acct_fut.await.map_err(CoreError::from) },
        async { holdings_fut.await.map_err(CoreError::from) },
    )?;

    if acct_rows.is_empty() {
        return Ok(Vec::new());
    }

    #[derive(Default)]
    struct AcctTodayAgg {
        value_pivot: Decimal,
        account_rate: Option<Decimal>,
        fx_missing: bool,
    }

    let rep_rate = fx.rate(&fx.reporting_currency);
    let mut val_by_acct: HashMap<Uuid, AcctTodayAgg> = HashMap::with_capacity(acct_rows.len());

    for h in holding_rows {
        let (Some(pt_qty), Some(pt_val)) = (h.pt_qty, h.pt_value) else {
            continue;
        };
        let qty = pt_qty.0;
        let snap_val = pt_val.0;
        let ar = fx.rate(&h.account_currency);

        let val = if h.is_cash {
            if !fx.has_currency(&h.inst_currency) {
                continue;
            }
            let uv = fx.rate(&h.inst_currency);
            holding_valuation(qty, uv, Some(snap_val), Some(qty), ar, rep_rate)
        } else {
            let (_, basis, _) = basis_from_agg(
                h.held_quantity.0,
                h.cost_basis.0,
                h.buy_cost.0,
                h.buy_qty.0,
                h.explained_now.0,
                h.explained_at.0,
            );
            let uv = h
                .price
                .zip(h.price_currency.as_deref())
                .and_then(|(px, pc)| fx.rate(pc).map(|r| px.0 * r));
            holding_valuation(qty, uv, Some(snap_val), Some(basis), ar, rep_rate)
        };

        let agg = val_by_acct.entry(h.account_id).or_default();
        agg.value_pivot += val.value;
        agg.account_rate = ar;
        agg.fx_missing |= val.fx_missing;
    }

    let mut ranked: Vec<(Decimal, AccountRow)> = Vec::with_capacity(val_by_acct.len());
    for a in acct_rows {
        let Some(agg) = val_by_acct.get(&a.account_id) else {
            continue;
        };
        let value = fx_convert(agg.value_pivot, Some(Decimal::ONE), rep_rate).unwrap_or_default();
        let value_native = fx_convert(agg.value_pivot, Some(Decimal::ONE), agg.account_rate);
        ranked.push((
            agg.value_pivot,
            AccountRow {
                account_id: a.account_id,
                connection_id: a.connection_id,
                name: a.name,
                color: a.color,
                type_key: a.type_key,
                value,
                currency: a.currency,
                value_native,
                fx_missing: agg.fx_missing,
                last_sync_at: a.last_sync_at,
                institution_key: a.institution_key,
                institution_name: a.institution_name,
                provider_key: a.provider_key,
            },
        ));
    }
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    Ok(ranked.into_iter().map(|(_, r)| r).collect())
}

pub struct AccountSeriesRow {
    pub account_id: Uuid,
    pub name: Arc<str>,
    pub color: Arc<str>,
    pub as_of: NaiveDate,
    pub value: Option<Decimal>,
}

pub async fn account_series(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<AccountSeriesRow>, CoreError> {
    let computed = valuation::evaluate_user_series(pool, user_id, from, to).await?;
    let n_acct = computed.accounts.len();
    if n_acct == 0 {
        return Ok(Vec::new());
    }

    let mut acct_order: Vec<usize> = (0..n_acct).collect();
    acct_order.sort_by_key(|&i| computed.accounts[i].account_id);

    let mut out = Vec::with_capacity(computed.days.len() * n_acct);
    for (di, &as_of) in computed.days.iter().enumerate() {
        let row_base = di * n_acct;
        let rep_rate = computed.rep_rates[di];
        for &ai in &acct_order {
            let agg = computed.per_day_account[row_base + ai];
            if !agg.has_any {
                continue;
            }
            let info = &computed.accounts[ai];
            out.push(AccountSeriesRow {
                account_id: info.account_id,
                name: Arc::clone(&info.name),
                color: Arc::clone(&info.color),
                as_of,
                value: fx_convert(agg.value_pivot, Some(Decimal::ONE), rep_rate),
            });
        }
    }
    Ok(out)
}
