use std::collections::HashMap;
use std::sync::Arc;

use chrono::{Datelike, Duration, NaiveDate, TimeZone, Utc};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::CoreError;
use crate::pg_decimal::{PgCurrencyVec, PgDateVec, PgDecimal, PgDecimalVec};
use crate::repo::series;

#[derive(Debug, Clone, Copy, Default)]
pub struct HoldingVal {
    pub value: Decimal,
    pub invested: Decimal,
    pub fx_missing: bool,
}

#[inline]
pub fn fx_convert(
    amount: Decimal,
    from_rate: Option<Decimal>,
    to_rate: Option<Decimal>,
) -> Option<Decimal> {
    let from = from_rate?;
    let to = to_rate?;
    if to.is_zero() {
        return None;
    }
    if from == to {
        return Some(amount);
    }
    if to == Decimal::ONE {
        return Some(amount * from);
    }
    if from == Decimal::ONE {
        return Some(amount / to);
    }
    Some((amount * from) / to)
}

#[inline]
pub fn holding_valuation(
    quantity: Decimal,
    unit_value: Option<Decimal>,
    provider_value: Option<Decimal>,
    basis: Option<Decimal>,
    account_rate: Option<Decimal>,
    reporting_rate: Option<Decimal>,
) -> HoldingVal {
    let provider_converted = provider_value.zip(account_rate).map(|(pv, ar)| pv * ar);
    let value = unit_value
        .map(|uv| quantity * uv)
        .or(provider_converted)
        .unwrap_or(Decimal::ZERO);
    let invested = basis
        .zip(account_rate)
        .map(|(b, ar)| b * ar)
        .unwrap_or(Decimal::ZERO);
    let qty_nonzero = !quantity.is_zero();
    let basis_nonzero = basis.is_some_and(|b| !b.is_zero());
    let reporting_missing = reporting_rate.is_none_or(|r| r.is_zero());
    let fx_missing = (qty_nonzero
        && unit_value.is_none()
        && provider_converted.unwrap_or(Decimal::ZERO).is_zero())
        || (basis_nonzero && account_rate.is_none())
        || ((qty_nonzero || basis_nonzero) && reporting_missing);
    HoldingVal {
        value,
        invested,
        fx_missing,
    }
}

pub fn basis_from_agg(
    held: Decimal,
    provider_basis: Decimal,
    buy_cost: Decimal,
    buy_qty: Decimal,
    explained_now: Decimal,
    explained_at: Decimal,
) -> (Decimal, Decimal, Option<Decimal>) {
    let mean_price = if buy_qty.is_zero() {
        None
    } else {
        Some(buy_cost / buy_qty)
    };
    let basis = match mean_price {
        None => provider_basis,
        Some(mp) if explained_now == held => mp * explained_at,
        Some(mp) => mp * explained_at + (provider_basis - mp * explained_now),
    };
    (explained_at, basis, mean_price)
}

struct FxSeries {
    anchor: Option<Decimal>,
    days: Vec<NaiveDate>,
    prices: Vec<Decimal>,
}

pub struct FxTable {
    pub base_currency: Option<String>,
    pub reporting_currency: String,
    pub today: NaiveDate,
    series: HashMap<String, FxSeries>,
}

impl FxTable {
    #[inline]
    pub fn is_trivial(&self, cur: &str) -> bool {
        self.base_currency
            .as_deref()
            .is_some_and(|b| b == self.reporting_currency && b == cur)
    }

    #[inline]
    pub fn rate_at(&self, cur: &str, day: NaiveDate) -> Option<Decimal> {
        if self.base_currency.as_deref() == Some(cur) {
            return Some(Decimal::ONE);
        }
        let s = self.series.get(cur)?;
        let idx = s.days.partition_point(|&d| d <= day);
        if idx == 0 {
            s.anchor
        } else {
            Some(s.prices[idx - 1])
        }
    }

    #[inline]
    pub fn convert(
        &self,
        amount: Decimal,
        from_cur: &str,
        to_cur: &str,
        day: NaiveDate,
    ) -> Option<Decimal> {
        if from_cur == to_cur && self.base_currency.as_deref() == Some(from_cur) {
            return Some(amount);
        }
        fx_convert(
            amount,
            self.rate_at(from_cur, day),
            self.rate_at(to_cur, day),
        )
    }

    #[inline]
    pub fn convert_to_reporting(
        &self,
        amount: Decimal,
        acct_cur: &str,
        day: NaiveDate,
    ) -> Option<Decimal> {
        if self.is_trivial(acct_cur) {
            return Some(amount);
        }
        fx_convert(
            amount,
            self.rate_at(acct_cur, day),
            self.rate_at(&self.reporting_currency, day),
        )
    }
}

pub async fn load_fx_table(
    pool: &PgPool,
    user_id: Uuid,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
) -> Result<Option<FxTable>, CoreError> {
    let from_ts = from.map(|d| Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()));
    let to_ts =
        to.map(|d| Utc.from_utc_datetime(&(d + Duration::days(1)).and_hms_opt(0, 0, 0).unwrap()));

    let rows = sqlx::query!(
        r#"
        with meta as materialized (
            select (select s.base_currency from app_settings s where s.id = 1) as base_currency,
                   u.currency as reporting_currency,
                   user_today($1) as today
            from users u
            where u.id = $1
        )
        select m.base_currency      as "base_currency?",
               m.reporting_currency as "reporting_currency!",
               m.today              as "today!",
               i.currency           as "fx_currency?",
               px.days              as "days?: PgDateVec",
               px.prices            as "prices?: PgDecimalVec",
               anc.unit_price       as "anchor?: PgDecimal"
        from meta m
        left join instrument i on i.kind = 'cash'
        left join lateral (
            select array_agg(s.day) as days,
                   array_agg(s.unit_price) as prices
            from (
                select (p.ts at time zone 'UTC')::date as day, p.unit_price
                from price p
                where i.id is not null
                  and (m.base_currency is null or i.currency <> m.base_currency)
                  and p.instrument_id = i.id
                  and ($2::timestamptz is null or p.ts >= $2)
                  and ($3::timestamptz is null or p.ts < $3)
                order by p.ts
            ) s
        ) px on true
        left join lateral (
            select p.unit_price
            from price p
            where i.id is not null
              and $2::timestamptz is not null
              and (m.base_currency is null or i.currency <> m.base_currency)
              and p.instrument_id = i.id
              and p.ts < $2
            order by p.ts desc
            limit 1
        ) anc on true
        "#,
        user_id,
        from_ts,
        to_ts,
    )
    .fetch_all(pool)
    .await?;

    let Some(first) = rows.first() else {
        return Ok(None);
    };
    let base_currency = first.base_currency.clone();
    let reporting_currency = first.reporting_currency.clone();
    let today = first.today;

    let mut series: HashMap<String, FxSeries> = HashMap::with_capacity(rows.len());
    for r in rows {
        if let Some(cur) = r.fx_currency
            && base_currency.as_deref() != Some(cur.as_str())
        {
            series.insert(
                cur,
                FxSeries {
                    anchor: r.anchor.map(|d| d.0),
                    days: r.days.map(|v| v.0).unwrap_or_default(),
                    prices: r.prices.map(|v| v.0).unwrap_or_default(),
                },
            );
        }
    }

    Ok(Some(FxTable {
        base_currency,
        reporting_currency,
        today,
        series,
    }))
}

pub struct LotEvent {
    pub day: NaiveDate,
    pub qty_delta: Decimal,
    pub realised_delta: Decimal,
}

pub struct LotSchedule {
    pub mean_price: Option<Decimal>,
    pub provider_basis: Decimal,
    pub held: Decimal,
    pub explained_now: Decimal,
    pub extra: Decimal,
    pub events: Vec<LotEvent>,
}

impl LotSchedule {
    pub fn build(
        held: Decimal,
        provider_basis: Decimal,
        lots: &[(NaiveDate, bool, Decimal, Decimal, Decimal)],
    ) -> Self {
        let mut buy_cost = Decimal::ZERO;
        let mut buy_qty = Decimal::ZERO;
        let mut explained_now = Decimal::ZERO;
        for &(_, is_buy, qty, unit_price, fee) in lots {
            if is_buy {
                buy_cost += qty * unit_price + fee;
                buy_qty += qty;
                explained_now += qty;
            } else {
                explained_now -= qty;
            }
        }
        let mean_price = if buy_qty.is_zero() {
            None
        } else {
            Some(buy_cost / buy_qty)
        };
        let extra = match mean_price {
            Some(mp) if explained_now != held => provider_basis - mp * explained_now,
            _ => Decimal::ZERO,
        };
        let mut events: Vec<LotEvent> = Vec::with_capacity(lots.len());
        for &(day, is_buy, qty, unit_price, fee) in lots {
            let qd = if is_buy { qty } else { -qty };
            let rd = if !is_buy {
                match mean_price {
                    Some(mp) => qty * (unit_price - mp) - fee,
                    None => Decimal::ZERO,
                }
            } else {
                Decimal::ZERO
            };
            if let Some(last) = events.last_mut()
                && last.day == day
            {
                last.qty_delta += qd;
                last.realised_delta += rd;
            } else {
                events.push(LotEvent {
                    day,
                    qty_delta: qd,
                    realised_delta: rd,
                });
            }
        }
        Self {
            mean_price,
            provider_basis,
            held,
            explained_now,
            extra,
            events,
        }
    }

    pub fn at(&self, day: NaiveDate) -> (Decimal, Decimal, Decimal) {
        let mut eq = Decimal::ZERO;
        let mut rl = Decimal::ZERO;
        for ev in &self.events {
            if ev.day > day {
                break;
            }
            eq += ev.qty_delta;
            rl += ev.realised_delta;
        }
        (eq, self.basis_for(eq), rl)
    }

    #[inline]
    pub fn basis_for(&self, explained_qty: Decimal) -> Decimal {
        match self.mean_price {
            None => self.provider_basis,
            Some(mp) if self.explained_now == self.held => mp * explained_qty,
            Some(mp) => mp * explained_qty + self.extra,
        }
    }

    pub fn eval_sorted_days(&self, days: &[NaiveDate], out_basis: &mut [Decimal]) {
        let mut ev_idx = 0usize;
        let mut eq = Decimal::ZERO;
        let mut cur_basis = self.basis_for(eq);
        for (i, &day) in days.iter().enumerate() {
            let mut changed = false;
            while ev_idx < self.events.len() && self.events[ev_idx].day <= day {
                eq += self.events[ev_idx].qty_delta;
                ev_idx += 1;
                changed = true;
            }
            if changed {
                cur_basis = self.basis_for(eq);
            }
            out_basis[i] = cur_basis;
        }
    }

    pub fn eval_sorted_days_full(
        &self,
        days: &[NaiveDate],
        out_eq: &mut [Decimal],
        out_basis: &mut [Decimal],
    ) {
        let mut ev_idx = 0usize;
        let mut eq = Decimal::ZERO;
        let mut cur_basis = self.basis_for(eq);
        for (i, &day) in days.iter().enumerate() {
            let mut changed = false;
            while ev_idx < self.events.len() && self.events[ev_idx].day <= day {
                eq += self.events[ev_idx].qty_delta;
                ev_idx += 1;
                changed = true;
            }
            if changed {
                cur_basis = self.basis_for(eq);
            }
            out_eq[i] = eq;
            out_basis[i] = cur_basis;
        }
    }
}

#[derive(Default)]
struct CurrencyInterner {
    names: Vec<String>,
    by_name: HashMap<String, u16>,
}

impl CurrencyInterner {
    fn intern(&mut self, s: &str) -> u16 {
        if let Some(&id) = self.by_name.get(s) {
            return id;
        }
        let id = self.names.len() as u16;
        self.names.push(s.to_owned());
        self.by_name.insert(s.to_owned(), id);
        id
    }

    fn len(&self) -> usize {
        self.names.len()
    }
}

pub struct UserHoldingMeta {
    pub holding_id: Uuid,
    pub account_id: Uuid,
    pub account_name: String,
    pub account_color: String,
    pub account_currency: String,
    pub instrument_id: Uuid,
    pub is_cash: bool,
    pub inst_currency: String,
    pub quantity: Decimal,
    pub cost_basis: Decimal,
}

struct CashInstRow {
    id: Uuid,
    currency: String,
}

struct LotRawRow {
    holding_id: Uuid,
    acquired_on: NaiveDate,
    is_buy: bool,
    quantity: PgDecimal,
    unit_price: PgDecimal,
    fee: PgDecimal,
}

struct PriceRangeRow {
    instrument_id: Uuid,
    days: PgDateVec,
    prices: PgDecimalVec,
    currencies: PgCurrencyVec,
}

struct PriceAnchorRow {
    instrument_id: Uuid,
    unit_price: Option<PgDecimal>,
    currency: Option<String>,
}

struct PointQtyGroupRow {
    holding_id: Uuid,
    days: PgDateVec,
    quantities: PgDecimalVec,
}

pub struct UserValContext {
    pub base_currency: Option<String>,
    pub reporting_currency: String,
    pub history_start: Option<NaiveDate>,
    pub holdings: Vec<UserHoldingMeta>,
    pub cash_inst_by_currency: HashMap<String, Uuid>,
    pub lots_by_holding: HashMap<Uuid, LotSchedule>,
}

fn build_val_context(
    base_currency: Option<String>,
    reporting_currency: String,
    history_start: Option<NaiveDate>,
    holdings: Vec<UserHoldingMeta>,
    cash_rows: Vec<CashInstRow>,
    lot_rows: Vec<LotRawRow>,
) -> UserValContext {
    let cash_inst_by_currency: HashMap<String, Uuid> =
        cash_rows.into_iter().map(|r| (r.currency, r.id)).collect();

    type RawLot = (NaiveDate, bool, Decimal, Decimal, Decimal);
    let mut grouped: HashMap<Uuid, Vec<RawLot>> = HashMap::new();
    for r in lot_rows {
        grouped.entry(r.holding_id).or_default().push((
            r.acquired_on,
            r.is_buy,
            r.quantity.0,
            r.unit_price.0,
            r.fee.0,
        ));
    }

    let mut lots_by_holding: HashMap<Uuid, LotSchedule> = HashMap::with_capacity(holdings.len());
    for h in &holdings {
        if !h.is_cash {
            let raw = grouped.get(&h.holding_id).map(Vec::as_slice).unwrap_or(&[]);
            lots_by_holding.insert(
                h.holding_id,
                LotSchedule::build(h.quantity, h.cost_basis, raw),
            );
        }
    }

    UserValContext {
        base_currency,
        reporting_currency,
        history_start,
        holdings,
        cash_inst_by_currency,
        lots_by_holding,
    }
}

pub async fn load_context(pool: &PgPool, user_id: Uuid) -> Result<UserValContext, CoreError> {
    let settings_fut = sqlx::query!(
        r#"
        with meta as materialized (
            select (select s.base_currency from app_settings s where s.id = 1) as base_currency,
                   u.currency as reporting_currency,
                   (
                       select min(least(
                           (select hs.as_of from holding_snapshot hs
                             where hs.holding_id = h.id
                             order by hs.as_of asc limit 1),
                           (select hb.as_of from holding_backfill hb
                             where hb.holding_id = h.id
                             order by hb.as_of asc limit 1)
                       ))
                       from holding h
                       join account a    on a.id = h.account_id
                       join connection c on c.id = a.connection_id
                       where c.user_id = $1
                   ) as history_start
            from users u
            where u.id = $1
        )
        select m.base_currency      as "base_currency?",
               m.reporting_currency as "reporting_currency!",
               m.history_start      as "history_start?",
               i.id                 as "cash_id?",
               i.currency           as "cash_currency?"
        from meta m
        left join instrument i on i.kind = 'cash'
        "#,
        user_id,
    )
    .fetch_all(pool);

    let holdings_fut = sqlx::query!(
        r#"
        select h.id          as "holding_id!",
               a.id          as "account_id!",
               a.name        as "account_name!",
               a.color       as "account_color",
               a.currency    as "account_currency!",
               i.id          as "instrument_id!",
               (i.kind = 'cash') as "is_cash!",
               i.currency    as "inst_currency!",
               h.quantity    as "quantity!: PgDecimal",
               h.cost_basis  as "cost_basis!: PgDecimal"
        from holding h
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        join instrument i on i.id = h.instrument_id
        where c.user_id = $1
        order by h.id
        "#,
        user_id,
    )
    .fetch_all(pool);

    let lots_fut = sqlx::query_as!(
        LotRawRow,
        r#"
        select l.holding_id     as "holding_id!",
               l.acquired_on    as "acquired_on!",
               (l.side = 'buy') as "is_buy!",
               l.quantity       as "quantity!: PgDecimal",
               l.unit_price     as "unit_price!: PgDecimal",
               l.fee            as "fee!: PgDecimal"
        from lot l
        join holding h    on h.id = l.holding_id
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        where c.user_id = $1
        order by l.holding_id, l.acquired_on
        "#,
        user_id,
    )
    .fetch_all(pool);

    let (settings_rows, holding_rows, lot_rows) = tokio::try_join!(
        async { settings_fut.await.map_err(CoreError::from) },
        async { holdings_fut.await.map_err(CoreError::from) },
        async { lots_fut.await.map_err(CoreError::from) },
    )?;

    let first = settings_rows
        .first()
        .ok_or(CoreError::NotFound("unknown user"))?;
    let base_currency = first.base_currency.clone();
    let reporting_currency = first.reporting_currency.clone();
    let history_start = first.history_start;
    let cash_rows: Vec<CashInstRow> = settings_rows
        .into_iter()
        .filter_map(|r| {
            Some(CashInstRow {
                id: r.cash_id?,
                currency: r.cash_currency?,
            })
        })
        .collect();

    let holdings: Vec<UserHoldingMeta> = holding_rows
        .into_iter()
        .map(|r| UserHoldingMeta {
            holding_id: r.holding_id,
            account_id: r.account_id,
            account_name: r.account_name,
            account_color: r.account_color,
            account_currency: r.account_currency,
            instrument_id: r.instrument_id,
            is_cash: r.is_cash,
            inst_currency: r.inst_currency,
            quantity: r.quantity.0,
            cost_basis: r.cost_basis.0,
        })
        .collect();

    Ok(build_val_context(
        base_currency,
        reporting_currency,
        history_start,
        holdings,
        cash_rows,
        lot_rows,
    ))
}

pub struct TodayFxContext {
    pub base_currency: Option<String>,
    pub reporting_currency: String,
    pub today: NaiveDate,
    pub rates: HashMap<String, Option<Decimal>>,
}

impl TodayFxContext {
    #[inline]
    pub fn rate(&self, cur: &str) -> Option<Decimal> {
        if self.base_currency.as_deref() == Some(cur) {
            return Some(Decimal::ONE);
        }
        self.rates.get(cur).copied().flatten()
    }

    #[inline]
    pub fn has_currency(&self, cur: &str) -> bool {
        self.base_currency.as_deref() == Some(cur) || self.rates.contains_key(cur)
    }
}

pub async fn load_today_fx(pool: &PgPool, user_id: Uuid) -> Result<TodayFxContext, CoreError> {
    let rows = sqlx::query!(
        r#"
        with meta as materialized (
            select (select s.base_currency from app_settings s where s.id = 1) as base_currency,
                   u.currency as reporting_currency,
                   user_today($1) as today
            from users u
            where u.id = $1
        )
        select m.base_currency      as "base_currency?",
               m.reporting_currency as "reporting_currency!",
               m.today              as "today!",
               i.currency           as "cash_currency?",
               px.unit_price        as "unit_price?: PgDecimal"
        from meta m
        left join instrument i on i.kind = 'cash'
        left join lateral (
            select p.unit_price
            from price p
            where i.id is not null
              and (m.base_currency is null or i.currency <> m.base_currency)
              and p.instrument_id = i.id
              and p.ts < ((m.today + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) px on true
        "#,
        user_id,
    )
    .fetch_all(pool)
    .await?;

    let first = rows.first().ok_or(CoreError::NotFound("unknown user"))?;
    let base_currency = first.base_currency.clone();
    let reporting_currency = first.reporting_currency.clone();
    let today = first.today;
    let mut rates: HashMap<String, Option<Decimal>> = HashMap::with_capacity(rows.len());
    for r in rows {
        if let Some(cur) = r.cash_currency {
            if base_currency.as_deref() == Some(cur.as_str()) {
                rates.insert(cur, Some(Decimal::ONE));
            } else {
                rates.insert(cur, r.unit_price.map(|p| p.0));
            }
        }
    }
    Ok(TodayFxContext {
        base_currency,
        reporting_currency,
        today,
        rates,
    })
}

#[inline]
fn friday_for(d: NaiveDate) -> NaiveDate {
    match d.weekday().number_from_monday() {
        6 => d - Duration::days(1),
        7 => d - Duration::days(2),
        _ => d,
    }
}

#[derive(Clone, Copy)]
struct PriceCell {
    unit_price: Decimal,
    cur_id: u16,
}

fn fill_prices_from_range(
    inst_ids: &[Uuid],
    days: &[NaiveDate],
    range_rows: Vec<PriceRangeRow>,
    anchor_rows: Vec<PriceAnchorRow>,
    interner: &mut CurrencyInterner,
) -> Vec<Option<PriceCell>> {
    let n_inst = inst_ids.len();
    let n_days = days.len();
    let mut grid: Vec<Option<PriceCell>> = vec![None; n_inst * n_days];
    if n_inst == 0 || n_days == 0 {
        return grid;
    }

    let inst_idx: HashMap<Uuid, usize> = inst_ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();

    let mut anchors: Vec<Option<PriceCell>> = vec![None; n_inst];
    for r in anchor_rows {
        if let (Some(px), Some(cur)) = (r.unit_price, r.currency)
            && let Some(&ii) = inst_idx.get(&r.instrument_id)
        {
            let cur_id = interner.intern(&cur);
            anchors[ii] = Some(PriceCell {
                unit_price: px.0,
                cur_id,
            });
        }
    }

    let mut filled = vec![false; n_inst];
    let mut cur_map: Vec<u16> = Vec::with_capacity(4);
    for r in range_rows {
        let Some(&ii) = inst_idx.get(&r.instrument_id) else {
            continue;
        };
        cur_map.clear();
        for c in &r.currencies.dict {
            cur_map.push(interner.intern(c));
        }
        let p_days = &r.days.0;
        let p_prices = &r.prices.0;
        let p_cids = &r.currencies.ids;
        let mut cur = anchors[ii];
        let mut p_idx = 0usize;
        let row = &mut grid[ii * n_days..(ii + 1) * n_days];
        for (di, &day) in days.iter().enumerate() {
            while p_idx < p_days.len() && p_days[p_idx] <= day {
                cur = Some(PriceCell {
                    unit_price: p_prices[p_idx],
                    cur_id: cur_map[p_cids[p_idx] as usize],
                });
                p_idx += 1;
            }
            row[di] = cur;
        }
        filled[ii] = true;
    }
    for ii in 0..n_inst {
        if !filled[ii]
            && let Some(anchor) = anchors[ii]
        {
            grid[ii * n_days..(ii + 1) * n_days].fill(Some(anchor));
        }
    }
    grid
}

async fn load_prices_flat(
    pool: &PgPool,
    inst_ids: &[Uuid],
    days: &[NaiveDate],
    interner: &mut CurrencyInterner,
) -> Result<Vec<Option<PriceCell>>, CoreError> {
    let n_inst = inst_ids.len();
    let n_days = days.len();
    let mut grid: Vec<Option<PriceCell>> = vec![None; n_inst * n_days];
    if n_inst == 0 || n_days == 0 {
        return Ok(grid);
    }

    let inst_idx: HashMap<Uuid, usize> = inst_ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();

    if n_days == 1 {
        let day = days[0];
        let cutoff =
            Utc.from_utc_datetime(&(day + Duration::days(1)).and_hms_opt(0, 0, 0).unwrap());
        let rows = sqlx::query_as!(
            PriceAnchorRow,
            r#"
            select u.id as "instrument_id!",
                   p.unit_price as "unit_price?: PgDecimal",
                   p.currency as "currency?"
            from unnest($1::uuid[]) as u(id)
            left join lateral (
                select p.unit_price, p.currency
                from price p
                where p.instrument_id = u.id
                  and p.ts < $2
                order by p.ts desc
                limit 1
            ) p on true
            "#,
            inst_ids,
            cutoff,
        )
        .fetch_all(pool)
        .await?;
        for r in rows {
            if let (Some(px), Some(cur)) = (r.unit_price, r.currency)
                && let Some(&ii) = inst_idx.get(&r.instrument_id)
            {
                let cur_id = interner.intern(&cur);
                grid[ii] = Some(PriceCell {
                    unit_price: px.0,
                    cur_id,
                });
            }
        }
        return Ok(grid);
    }

    let min_day = days[0];
    let max_day = days[n_days - 1];
    let span = (max_day - min_day).num_days();

    if span <= 400 || n_inst <= 4 || (n_days as i64) * 3 >= span {
        let min_ts = Utc.from_utc_datetime(&min_day.and_hms_opt(0, 0, 0).unwrap());
        let max_ts =
            Utc.from_utc_datetime(&(max_day + Duration::days(1)).and_hms_opt(0, 0, 0).unwrap());
        let (range_rows, anchor_rows) = tokio::try_join!(
            async {
                sqlx::query_as!(
                    PriceRangeRow,
                    r#"
                    select instrument_id as "instrument_id!",
                           array_agg(day) as "days!: PgDateVec",
                           array_agg(unit_price) as "prices!: PgDecimalVec",
                           array_agg(currency) as "currencies!: PgCurrencyVec"
                    from (
                        select p.instrument_id, (p.ts at time zone 'UTC')::date as day,
                               p.unit_price, p.currency
                        from price p
                        where p.instrument_id = any($1)
                          and p.ts >= $2
                          and p.ts < $3
                        order by p.instrument_id, p.ts
                    ) s
                    group by instrument_id
                    "#,
                    inst_ids,
                    min_ts,
                    max_ts,
                )
                .fetch_all(pool)
                .await
                .map_err(CoreError::from)
            },
            async {
                sqlx::query_as!(
                    PriceAnchorRow,
                    r#"
                    select u.id as "instrument_id!",
                           p.unit_price as "unit_price?: PgDecimal",
                           p.currency as "currency?"
                    from unnest($1::uuid[]) as u(id)
                    left join lateral (
                        select p.unit_price, p.currency
                        from price p
                        where p.instrument_id = u.id
                          and p.ts < $2
                        order by p.ts desc
                        limit 1
                    ) p on true
                    "#,
                    inst_ids,
                    min_ts,
                )
                .fetch_all(pool)
                .await
                .map_err(CoreError::from)
            },
        )?;

        return Ok(fill_prices_from_range(
            inst_ids,
            days,
            range_rows,
            anchor_rows,
            interner,
        ));
    }

    let mut probe_days: Vec<NaiveDate> = Vec::with_capacity(n_days * 2);
    for &d in days {
        probe_days.push(d);
        let fri = friday_for(d);
        if fri != d {
            probe_days.push(fri);
        }
    }
    probe_days.sort_unstable();
    probe_days.dedup();
    let probe_ts: Vec<chrono::DateTime<Utc>> = probe_days
        .iter()
        .map(|d| Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()))
        .collect();

    let fetched = sqlx::query_as!(
        PriceRangeRow,
        r#"
        select p.instrument_id as "instrument_id!",
               array_agg((p.ts at time zone 'UTC')::date) as "days!: PgDateVec",
               array_agg(p.unit_price) as "prices!: PgDecimalVec",
               array_agg(p.currency) as "currencies!: PgCurrencyVec"
        from price p
        where p.instrument_id = any($1)
          and p.ts = any($2)
        group by p.instrument_id
        "#,
        inst_ids,
        &probe_ts,
    )
    .fetch_all(pool)
    .await?;

    let n_probe = probe_days.len();
    let min_probe = probe_days[0];
    let probe_span = (probe_days[n_probe - 1] - min_probe).num_days() as usize + 1;
    let mut probe_offset: Vec<u16> = vec![u16::MAX; probe_span];
    for (pi, &pd) in probe_days.iter().enumerate() {
        probe_offset[(pd - min_probe).num_days() as usize] = pi as u16;
    }
    let day_to_exact: Vec<usize> = days
        .iter()
        .map(|d| probe_offset[(*d - min_probe).num_days() as usize] as usize)
        .collect();
    let day_to_fri: Vec<usize> = days
        .iter()
        .map(|d| probe_offset[(friday_for(*d) - min_probe).num_days() as usize] as usize)
        .collect();

    let mut seen_inst = vec![false; n_inst];
    let mut inst_probe: Vec<Option<PriceCell>> = vec![None; n_probe];
    let mut cur_map: Vec<u16> = Vec::with_capacity(4);
    let mut miss_inst: Vec<Uuid> = Vec::new();
    let mut miss_day: Vec<NaiveDate> = Vec::new();
    let mut miss_coords: Vec<usize> = Vec::new();

    for r in fetched {
        let Some(&ii) = inst_idx.get(&r.instrument_id) else {
            continue;
        };
        seen_inst[ii] = true;
        inst_probe.fill(None);
        cur_map.clear();
        for c in &r.currencies.dict {
            cur_map.push(interner.intern(c));
        }
        for ((&d, &px), &cid) in r.days.0.iter().zip(&r.prices.0).zip(&r.currencies.ids) {
            let off = (d - min_probe).num_days();
            if off >= 0 && (off as usize) < probe_span {
                let pi = probe_offset[off as usize];
                if pi != u16::MAX {
                    inst_probe[pi as usize] = Some(PriceCell {
                        unit_price: px,
                        cur_id: cur_map[cid as usize],
                    });
                }
            }
        }
        let g_row = &mut grid[ii * n_days..(ii + 1) * n_days];
        let iid = inst_ids[ii];
        for di in 0..n_days {
            if let Some(cell) = inst_probe[day_to_exact[di]].or(inst_probe[day_to_fri[di]]) {
                g_row[di] = Some(cell);
            } else {
                miss_inst.push(iid);
                miss_day.push(days[di]);
                miss_coords.push(ii * n_days + di);
            }
        }
    }

    for (ii, &iid) in inst_ids.iter().enumerate() {
        if !seen_inst[ii] {
            for (di, &day) in days.iter().enumerate() {
                miss_inst.push(iid);
                miss_day.push(day);
                miss_coords.push(ii * n_days + di);
            }
        }
    }

    if !miss_inst.is_empty() {
        let fb_rows = sqlx::query!(
            r#"
            select p.unit_price as "unit_price?: PgDecimal",
                   p.currency as "currency?"
            from unnest($1::uuid[], $2::date[]) with ordinality as m(inst, day, ord)
            left join lateral (
                select p.unit_price, p.currency
                from price p
                where p.instrument_id = m.inst
                  and p.ts < ((m.day + 1)::timestamp at time zone 'UTC')
                order by p.ts desc
                limit 1
            ) p on true
            order by m.ord
            "#,
            &miss_inst,
            &miss_day,
        )
        .fetch_all(pool)
        .await?;

        for (slot, r) in miss_coords.into_iter().zip(fb_rows) {
            if let (Some(px), Some(cur)) = (r.unit_price, r.currency) {
                let cur_id = interner.intern(&cur);
                grid[slot] = Some(PriceCell {
                    unit_price: px.0,
                    cur_id,
                });
            }
        }
    }

    Ok(grid)
}

async fn fill_missing_point_qtys(
    pool: &PgPool,
    holding_ids: &[Uuid],
    days: &[NaiveDate],
    grid: &mut [Option<Decimal>],
    filled: usize,
) -> Result<(), CoreError> {
    let n_h = holding_ids.len();
    let n_d = days.len();
    if filled >= n_h * n_d {
        return Ok(());
    }
    let mut miss_h: Vec<Uuid> = Vec::new();
    let mut miss_d: Vec<NaiveDate> = Vec::new();
    let mut miss_coords: Vec<usize> = Vec::new();
    for (hi, &hid) in holding_ids.iter().enumerate() {
        for (di, &d) in days.iter().enumerate() {
            let slot = hi * n_d + di;
            if grid[slot].is_none() {
                miss_h.push(hid);
                miss_d.push(d);
                miss_coords.push(slot);
            }
        }
    }
    let fb_rows = sqlx::query!(
        r#"
        select snap.quantity as "quantity?: PgDecimal"
        from unnest($1::uuid[], $2::date[]) with ordinality as m(hid, day, ord)
        left join lateral (
            select q.quantity
            from (
                (select hs.as_of, hs.quantity from holding_snapshot hs
                 where hs.holding_id = m.hid and hs.as_of <= m.day
                 order by hs.as_of desc limit 1)
                union all
                (select hb.as_of, hb.quantity from holding_backfill hb
                 where hb.holding_id = m.hid and hb.as_of <= m.day
                 order by hb.as_of desc limit 1)
            ) q
            order by q.as_of desc
            limit 1
        ) snap on true
        order by m.ord
        "#,
        &miss_h,
        &miss_d,
    )
    .fetch_all(pool)
    .await?;

    for (slot, r) in miss_coords.into_iter().zip(fb_rows) {
        if let Some(q) = r.quantity {
            grid[slot] = Some(q.0);
        }
    }
    Ok(())
}

fn scatter_qty_groups(
    h_idx: &HashMap<Uuid, usize>,
    days: &[NaiveDate],
    bf_rows: Vec<PointQtyGroupRow>,
    hs_rows: Vec<PointQtyGroupRow>,
) -> (Vec<Option<Decimal>>, usize) {
    let n_h = h_idx.len();
    let n_d = days.len();
    let mut grid: Vec<Option<Decimal>> = vec![None; n_h * n_d];
    if n_h == 0 || n_d == 0 {
        return (grid, 0);
    }

    let min_day = days[0];
    let max_day = days[n_d - 1];
    let day_span = (max_day - min_day).num_days() as usize + 1;
    let contiguous = day_span == n_d;

    let mut day_offset: Vec<u16> = Vec::new();
    if !contiguous {
        day_offset.resize(day_span, u16::MAX);
        for (di, &d) in days.iter().enumerate() {
            day_offset[(d - min_day).num_days() as usize] = di as u16;
        }
    }

    let mut filled = 0usize;
    for r in bf_rows.into_iter().chain(hs_rows) {
        let Some(&hi) = h_idx.get(&r.holding_id) else {
            continue;
        };
        let row_base = hi * n_d;
        for (&d, &q) in r.days.0.iter().zip(&r.quantities.0) {
            let off = (d - min_day).num_days();
            if off < 0 || (off as usize) >= day_span {
                continue;
            }
            let di = if contiguous {
                off as usize
            } else {
                let idx = day_offset[off as usize];
                if idx == u16::MAX {
                    continue;
                }
                idx as usize
            };
            let slot = row_base + di;
            if grid[slot].is_none() {
                filled += 1;
            }
            grid[slot] = Some(q);
        }
    }

    (grid, filled)
}

async fn load_point_qtys_flat(
    pool: &PgPool,
    holding_ids: &[Uuid],
    days: &[NaiveDate],
) -> Result<Vec<Option<Decimal>>, CoreError> {
    let n_h = holding_ids.len();
    let n_d = days.len();
    if n_h == 0 || n_d == 0 {
        return Ok(vec![None; n_h * n_d]);
    }

    let h_idx: HashMap<Uuid, usize> = holding_ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();

    if n_d == 1 {
        let mut grid: Vec<Option<Decimal>> = vec![None; n_h];
        let day = days[0];
        let rows = sqlx::query!(
            r#"
            select u.id as "holding_id!",
                   snap.quantity as "quantity?: PgDecimal"
            from unnest($1::uuid[]) as u(id)
            left join lateral (
                select q.quantity
                from (
                    (select hs.as_of, hs.quantity from holding_snapshot hs
                     where hs.holding_id = u.id and hs.as_of <= $2
                     order by hs.as_of desc limit 1)
                    union all
                    (select hb.as_of, hb.quantity from holding_backfill hb
                     where hb.holding_id = u.id and hb.as_of <= $2
                     order by hb.as_of desc limit 1)
                ) q
                order by q.as_of desc
                limit 1
            ) snap on true
            "#,
            holding_ids,
            day,
        )
        .fetch_all(pool)
        .await?;
        for r in rows {
            if let Some(q) = r.quantity
                && let Some(&hi) = h_idx.get(&r.holding_id)
            {
                grid[hi] = Some(q.0);
            }
        }
        return Ok(grid);
    }

    let min_day = days[0];
    let max_day = days[n_d - 1];
    let contiguous = (max_day - min_day).num_days() as usize + 1 == n_d;

    let (bf_rows, hs_rows) = if contiguous {
        tokio::try_join!(
            async {
                sqlx::query_as!(
                    PointQtyGroupRow,
                    r#"
                    select hb.holding_id as "holding_id!",
                           array_agg(hb.as_of) as "days!: PgDateVec",
                           array_agg(hb.quantity) as "quantities!: PgDecimalVec"
                    from holding_backfill hb
                    where hb.holding_id = any($1)
                      and hb.as_of >= $2 and hb.as_of <= $3
                    group by hb.holding_id
                    "#,
                    holding_ids,
                    min_day,
                    max_day,
                )
                .fetch_all(pool)
                .await
                .map_err(CoreError::from)
            },
            async {
                sqlx::query_as!(
                    PointQtyGroupRow,
                    r#"
                    select hs.holding_id as "holding_id!",
                           array_agg(hs.as_of) as "days!: PgDateVec",
                           array_agg(hs.quantity) as "quantities!: PgDecimalVec"
                    from holding_snapshot hs
                    where hs.holding_id = any($1)
                      and hs.as_of >= $2 and hs.as_of <= $3
                    group by hs.holding_id
                    "#,
                    holding_ids,
                    min_day,
                    max_day,
                )
                .fetch_all(pool)
                .await
                .map_err(CoreError::from)
            },
        )?
    } else {
        tokio::try_join!(
            async {
                sqlx::query_as!(
                    PointQtyGroupRow,
                    r#"
                    select hb.holding_id as "holding_id!",
                           array_agg(hb.as_of) as "days!: PgDateVec",
                           array_agg(hb.quantity) as "quantities!: PgDecimalVec"
                    from holding_backfill hb
                    where hb.holding_id = any($1)
                      and hb.as_of >= $2 and hb.as_of <= $3
                      and hb.as_of = any($4)
                    group by hb.holding_id
                    "#,
                    holding_ids,
                    min_day,
                    max_day,
                    days,
                )
                .fetch_all(pool)
                .await
                .map_err(CoreError::from)
            },
            async {
                sqlx::query_as!(
                    PointQtyGroupRow,
                    r#"
                    select hs.holding_id as "holding_id!",
                           array_agg(hs.as_of) as "days!: PgDateVec",
                           array_agg(hs.quantity) as "quantities!: PgDecimalVec"
                    from holding_snapshot hs
                    where hs.holding_id = any($1)
                      and hs.as_of >= $2 and hs.as_of <= $3
                      and hs.as_of = any($4)
                    group by hs.holding_id
                    "#,
                    holding_ids,
                    min_day,
                    max_day,
                    days,
                )
                .fetch_all(pool)
                .await
                .map_err(CoreError::from)
            },
        )?
    };

    let (mut grid, filled) = scatter_qty_groups(&h_idx, days, bf_rows, hs_rows);
    fill_missing_point_qtys(pool, holding_ids, days, &mut grid, filled).await?;
    Ok(grid)
}

pub struct ComputedDayValues {
    pub days: Vec<NaiveDate>,
    pub rep_rates: Vec<Option<Decimal>>,
    pub accounts: Vec<AccountInfo>,
    pub per_day_account: Vec<AccountDayAgg>,
}

#[derive(Debug, Clone)]
pub struct AccountInfo {
    pub account_id: Uuid,
    pub name: Arc<str>,
    pub color: Arc<str>,
    pub currency: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AccountDayAgg {
    pub has_any: bool,
    pub value_pivot: Decimal,
    pub invested_pivot: Decimal,
    pub fx_missing: bool,
}

pub async fn evaluate_user_series(
    pool: &PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<ComputedDayValues, CoreError> {
    let span = (to - from).num_days();
    if from <= to && span < series::CHART_TARGET_POINTS as i64 {
        return evaluate_user_series_short(pool, user_id, from, to).await;
    }

    let ctx = load_context(pool, user_id).await?;
    let start = ctx.history_start.map_or(from, |h| h.max(from));
    let mut days = series::sample_days(start, to, series::CHART_TARGET_POINTS);
    days.sort_unstable();
    days.dedup();
    let n_d = days.len();
    if n_d == 0 || ctx.holdings.is_empty() {
        return Ok(ComputedDayValues {
            days: Vec::new(),
            rep_rates: Vec::new(),
            accounts: Vec::new(),
            per_day_account: Vec::new(),
        });
    }

    let (
        mut interner,
        base_cur_id,
        rep_cur_id,
        accounts,
        acct_cur_ids,
        holding_acct_idx,
        sec_inst_ids,
        sec_inst_map,
        holding_inst_cur_ids,
        foreign_fx_ids,
        foreign_fx_cur_ids,
    ) = prepare_series_index(&ctx);

    let holding_ids: Vec<Uuid> = ctx.holdings.iter().map(|h| h.holding_id).collect();
    let n_sec = sec_inst_ids.len();
    let mut all_price_ids = Vec::with_capacity(n_sec + foreign_fx_ids.len());
    all_price_ids.extend_from_slice(&sec_inst_ids);
    all_price_ids.extend_from_slice(&foreign_fx_ids);

    let (all_prices, point_qtys) = tokio::try_join!(
        load_prices_flat(pool, &all_price_ids, &days, &mut interner),
        load_point_qtys_flat(pool, &holding_ids, &days),
    )?;

    finish_series_eval(
        pool,
        &ctx,
        days,
        &interner,
        base_cur_id,
        rep_cur_id,
        accounts,
        &acct_cur_ids,
        &holding_acct_idx,
        &sec_inst_map,
        n_sec,
        &holding_inst_cur_ids,
        &foreign_fx_cur_ids,
        &all_prices,
        &point_qtys,
    )
    .await
}

async fn evaluate_user_series_short(
    pool: &PgPool,
    user_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<ComputedDayValues, CoreError> {
    let min_ts = Utc.from_utc_datetime(&from.and_hms_opt(0, 0, 0).unwrap());
    let max_ts = Utc.from_utc_datetime(&(to + Duration::days(1)).and_hms_opt(0, 0, 0).unwrap());

    let ctx_fut = load_context(pool, user_id);

    let range_fut = sqlx::query_as!(
        PriceRangeRow,
        r#"
        with base as (select s.base_currency as code from app_settings s where s.id = 1),
        needed as (
            select distinct h.instrument_id as id
            from holding h
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            join instrument i on i.id = h.instrument_id
            where c.user_id = $1 and i.kind <> 'cash'
            union
            select i.id
            from instrument i
            left join base b on true
            where i.kind = 'cash' and (b.code is null or i.currency <> b.code)
        )
        select instrument_id as "instrument_id!",
               array_agg(day) as "days!: PgDateVec",
               array_agg(unit_price) as "prices!: PgDecimalVec",
               array_agg(currency) as "currencies!: PgCurrencyVec"
        from (
            select p.instrument_id, (p.ts at time zone 'UTC')::date as day,
                   p.unit_price, p.currency
            from price p
            where p.instrument_id in (select id from needed)
              and p.ts >= $2
              and p.ts < $3
            order by p.instrument_id, p.ts
        ) s
        group by instrument_id
        "#,
        user_id,
        min_ts,
        max_ts,
    )
    .fetch_all(pool);

    let anchor_fut = sqlx::query_as!(
        PriceAnchorRow,
        r#"
        with base as (select s.base_currency as code from app_settings s where s.id = 1),
        needed as (
            select distinct h.instrument_id as id
            from holding h
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            join instrument i on i.id = h.instrument_id
            where c.user_id = $1 and i.kind <> 'cash'
            union
            select i.id
            from instrument i
            left join base b on true
            where i.kind = 'cash' and (b.code is null or i.currency <> b.code)
        )
        select n.id as "instrument_id!",
               p.unit_price as "unit_price?: PgDecimal",
               p.currency as "currency?"
        from needed n
        left join lateral (
            select p.unit_price, p.currency
            from price p
            where p.instrument_id = n.id
              and p.ts < $2
            order by p.ts desc
            limit 1
        ) p on true
        "#,
        user_id,
        min_ts,
    )
    .fetch_all(pool);

    let bf_fut = sqlx::query_as!(
        PointQtyGroupRow,
        r#"
        select hb.holding_id as "holding_id!",
               array_agg(hb.as_of) as "days!: PgDateVec",
               array_agg(hb.quantity) as "quantities!: PgDecimalVec"
        from holding_backfill hb
        where hb.holding_id in (
            select h.id from holding h
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = $1
        )
          and hb.as_of >= $2 and hb.as_of <= $3
        group by hb.holding_id
        "#,
        user_id,
        from,
        to,
    )
    .fetch_all(pool);

    let hs_fut = sqlx::query_as!(
        PointQtyGroupRow,
        r#"
        select hs.holding_id as "holding_id!",
               array_agg(hs.as_of) as "days!: PgDateVec",
               array_agg(hs.quantity) as "quantities!: PgDecimalVec"
        from holding_snapshot hs
        where hs.holding_id in (
            select h.id from holding h
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = $1
        )
          and hs.as_of >= $2 and hs.as_of <= $3
        group by hs.holding_id
        "#,
        user_id,
        from,
        to,
    )
    .fetch_all(pool);

    let (ctx, range_rows, anchor_rows, bf_rows, hs_rows) = tokio::try_join!(
        ctx_fut,
        async { range_fut.await.map_err(CoreError::from) },
        async { anchor_fut.await.map_err(CoreError::from) },
        async { bf_fut.await.map_err(CoreError::from) },
        async { hs_fut.await.map_err(CoreError::from) },
    )?;

    let start = ctx.history_start.map_or(from, |h| h.max(from));
    let mut days = series::sample_days(start, to, series::CHART_TARGET_POINTS);
    days.sort_unstable();
    days.dedup();
    if days.is_empty() || ctx.holdings.is_empty() {
        return Ok(ComputedDayValues {
            days: Vec::new(),
            rep_rates: Vec::new(),
            accounts: Vec::new(),
            per_day_account: Vec::new(),
        });
    }

    let (
        mut interner,
        base_cur_id,
        rep_cur_id,
        accounts,
        acct_cur_ids,
        holding_acct_idx,
        sec_inst_ids,
        sec_inst_map,
        holding_inst_cur_ids,
        foreign_fx_ids,
        foreign_fx_cur_ids,
    ) = prepare_series_index(&ctx);

    let holding_ids: Vec<Uuid> = ctx.holdings.iter().map(|h| h.holding_id).collect();
    let h_idx: HashMap<Uuid, usize> = holding_ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();

    let n_sec = sec_inst_ids.len();
    let mut all_price_ids = Vec::with_capacity(n_sec + foreign_fx_ids.len());
    all_price_ids.extend_from_slice(&sec_inst_ids);
    all_price_ids.extend_from_slice(&foreign_fx_ids);

    let all_prices = fill_prices_from_range(
        &all_price_ids,
        &days,
        range_rows,
        anchor_rows,
        &mut interner,
    );
    let (mut point_qtys, filled) = scatter_qty_groups(&h_idx, &days, bf_rows, hs_rows);
    fill_missing_point_qtys(pool, &holding_ids, &days, &mut point_qtys, filled).await?;

    finish_series_eval(
        pool,
        &ctx,
        days,
        &interner,
        base_cur_id,
        rep_cur_id,
        accounts,
        &acct_cur_ids,
        &holding_acct_idx,
        &sec_inst_map,
        n_sec,
        &holding_inst_cur_ids,
        &foreign_fx_cur_ids,
        &all_prices,
        &point_qtys,
    )
    .await
}

#[allow(clippy::type_complexity)]
fn prepare_series_index(
    ctx: &UserValContext,
) -> (
    CurrencyInterner,
    Option<u16>,
    u16,
    Vec<AccountInfo>,
    Vec<u16>,
    Vec<usize>,
    Vec<Uuid>,
    HashMap<Uuid, usize>,
    Vec<u16>,
    Vec<Uuid>,
    Vec<u16>,
) {
    let mut interner = CurrencyInterner::default();
    let base_cur_id = ctx.base_currency.as_deref().map(|c| interner.intern(c));
    let rep_cur_id = interner.intern(&ctx.reporting_currency);

    let mut accounts: Vec<AccountInfo> = Vec::new();
    let mut acct_cur_ids: Vec<u16> = Vec::new();
    let mut acct_idx_map: HashMap<Uuid, usize> = HashMap::new();
    let mut holding_acct_idx: Vec<usize> = Vec::with_capacity(ctx.holdings.len());
    for h in &ctx.holdings {
        let ai = *acct_idx_map.entry(h.account_id).or_insert_with(|| {
            let idx = accounts.len();
            acct_cur_ids.push(interner.intern(&h.account_currency));
            accounts.push(AccountInfo {
                account_id: h.account_id,
                name: Arc::from(h.account_name.as_str()),
                color: Arc::from(h.account_color.as_str()),
                currency: h.account_currency.clone(),
            });
            idx
        });
        holding_acct_idx.push(ai);
    }

    let mut sec_inst_ids: Vec<Uuid> = Vec::new();
    let mut holding_inst_cur_ids: Vec<u16> = Vec::with_capacity(ctx.holdings.len());
    for h in &ctx.holdings {
        holding_inst_cur_ids.push(interner.intern(&h.inst_currency));
        if !h.is_cash {
            sec_inst_ids.push(h.instrument_id);
        }
    }
    sec_inst_ids.sort_unstable();
    sec_inst_ids.dedup();
    let sec_inst_map: HashMap<Uuid, usize> = sec_inst_ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();

    let mut foreign_fx_ids: Vec<Uuid> = Vec::new();
    let mut foreign_fx_cur_ids: Vec<u16> = Vec::new();
    for (cur, &cid) in &ctx.cash_inst_by_currency {
        if ctx.base_currency.as_deref() != Some(cur.as_str()) {
            let cid_interned = interner.intern(cur);
            foreign_fx_ids.push(cid);
            foreign_fx_cur_ids.push(cid_interned);
        }
    }

    (
        interner,
        base_cur_id,
        rep_cur_id,
        accounts,
        acct_cur_ids,
        holding_acct_idx,
        sec_inst_ids,
        sec_inst_map,
        holding_inst_cur_ids,
        foreign_fx_ids,
        foreign_fx_cur_ids,
    )
}

struct DeferredFallback {
    ai: usize,
    di: usize,
    holding_id: Uuid,
    day: NaiveDate,
    qty: Decimal,
    basis: Decimal,
    ar: Option<Decimal>,
    rr: Option<Decimal>,
}

#[allow(clippy::too_many_arguments)]
async fn finish_series_eval(
    pool: &PgPool,
    ctx: &UserValContext,
    days: Vec<NaiveDate>,
    interner: &CurrencyInterner,
    base_cur_id: Option<u16>,
    rep_cur_id: u16,
    accounts: Vec<AccountInfo>,
    acct_cur_ids: &[u16],
    holding_acct_idx: &[usize],
    sec_inst_map: &HashMap<Uuid, usize>,
    n_sec: usize,
    holding_inst_cur_ids: &[u16],
    foreign_fx_cur_ids: &[u16],
    all_prices: &[Option<PriceCell>],
    point_qtys: &[Option<Decimal>],
) -> Result<ComputedDayValues, CoreError> {
    let n_d = days.len();
    let n_acct = accounts.len();
    let n_cur = interner.len();
    let mut fx_slot_by_cur: Vec<Option<usize>> = vec![None; n_cur];
    for (fi, &cid) in foreign_fx_cur_ids.iter().enumerate() {
        fx_slot_by_cur[cid as usize] = Some(n_sec + fi);
    }

    let fx_rate_at = |cur_id: u16, di: usize| -> Option<Decimal> {
        if base_cur_id == Some(cur_id) {
            return Some(Decimal::ONE);
        }
        fx_slot_by_cur
            .get(cur_id as usize)
            .copied()
            .flatten()
            .and_then(|pi| all_prices[pi * n_d + di].map(|c| c.unit_price))
    };

    let has_fx_entry = |cur_id: u16| -> bool {
        base_cur_id == Some(cur_id)
            || fx_slot_by_cur
                .get(cur_id as usize)
                .copied()
                .flatten()
                .is_some()
    };

    let rep_rates: Vec<Option<Decimal>> = (0..n_d).map(|di| fx_rate_at(rep_cur_id, di)).collect();

    let mut per_day_account: Vec<AccountDayAgg> = vec![AccountDayAgg::default(); n_d * n_acct];
    let mut basis_buf: Vec<Decimal> = vec![Decimal::ZERO; n_d];
    let mut deferred: Vec<DeferredFallback> = Vec::new();

    for (hi, h) in ctx.holdings.iter().enumerate() {
        let ai = holding_acct_idx[hi];
        let acct_cur_id = acct_cur_ids[ai];
        let p_base = hi * n_d;
        if h.is_cash {
            let inst_cur_id = holding_inst_cur_ids[hi];
            if !has_fx_entry(inst_cur_id) {
                continue;
            }
            for di in 0..n_d {
                let Some(qty) = point_qtys[p_base + di] else {
                    continue;
                };
                let uv = fx_rate_at(inst_cur_id, di);
                let ar = fx_rate_at(acct_cur_id, di);
                let rr = rep_rates[di];
                if uv.is_none() {
                    deferred.push(DeferredFallback {
                        ai,
                        di,
                        holding_id: h.holding_id,
                        day: days[di],
                        qty,
                        basis: qty,
                        ar,
                        rr,
                    });
                    continue;
                }
                let v = holding_valuation(qty, uv, None, Some(qty), ar, rr);
                let agg = &mut per_day_account[di * n_acct + ai];
                agg.has_any = true;
                agg.value_pivot += v.value;
                agg.invested_pivot += v.invested;
                agg.fx_missing |= v.fx_missing;
            }
        } else {
            let si = sec_inst_map[&h.instrument_id];
            let s_base = si * n_d;
            let sched = &ctx.lots_by_holding[&h.holding_id];
            sched.eval_sorted_days(&days, &mut basis_buf);
            for di in 0..n_d {
                let Some(qty) = point_qtys[p_base + di] else {
                    continue;
                };
                let uv = all_prices[s_base + di]
                    .and_then(|pe| fx_rate_at(pe.cur_id, di).map(|r| pe.unit_price * r));
                let ar = fx_rate_at(acct_cur_id, di);
                let rr = rep_rates[di];
                if uv.is_none() {
                    deferred.push(DeferredFallback {
                        ai,
                        di,
                        holding_id: h.holding_id,
                        day: days[di],
                        qty,
                        basis: basis_buf[di],
                        ar,
                        rr,
                    });
                    continue;
                }
                let v = holding_valuation(qty, uv, None, Some(basis_buf[di]), ar, rr);
                let agg = &mut per_day_account[di * n_acct + ai];
                agg.has_any = true;
                agg.value_pivot += v.value;
                agg.invested_pivot += v.invested;
                agg.fx_missing |= v.fx_missing;
            }
        }
    }

    if !deferred.is_empty() {
        let fb_hids: Vec<Uuid> = deferred.iter().map(|d| d.holding_id).collect();
        let fb_days: Vec<NaiveDate> = deferred.iter().map(|d| d.day).collect();
        let fb_vals = sqlx::query!(
            r#"
            select snap.value as "value?: PgDecimal"
            from unnest($1::uuid[], $2::date[]) with ordinality as m(hid, day, ord)
            left join lateral (
                select q.value
                from (
                    (select hs.as_of, hs.value from holding_snapshot hs
                     where hs.holding_id = m.hid and hs.as_of <= m.day
                     order by hs.as_of desc limit 1)
                    union all
                    (select hb.as_of, hb.value from holding_backfill hb
                     where hb.holding_id = m.hid and hb.as_of <= m.day
                     order by hb.as_of desc limit 1)
                ) q
                order by q.as_of desc
                limit 1
            ) snap on true
            order by m.ord
            "#,
            &fb_hids,
            &fb_days,
        )
        .fetch_all(pool)
        .await?;

        for (d, r) in deferred.into_iter().zip(fb_vals) {
            let v = holding_valuation(d.qty, None, r.value.map(|v| v.0), Some(d.basis), d.ar, d.rr);
            let agg = &mut per_day_account[d.di * n_acct + d.ai];
            agg.has_any = true;
            agg.value_pivot += v.value;
            agg.invested_pivot += v.invested;
            agg.fx_missing |= v.fx_missing;
        }
    }

    Ok(ComputedDayValues {
        days,
        rep_rates,
        accounts,
        per_day_account,
    })
}
