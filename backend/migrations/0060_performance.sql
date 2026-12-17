-- Performance indexes and set-based rewrites of valuation and budget SQL functions.
-- Behaviour and return shapes are unchanged.

-- Foreign-key and predicate indexes missing from earlier migrations.
create index connection_user_idx on connection (user_id);
create index account_connection_idx on account (connection_id);
create index holding_instrument_idx on holding (instrument_id);
create index session_expires_at_idx on session (expires_at);

create index transaction_ai_pending_idx
    on transaction (account_id, spent_on desc)
    where category_source is null and budget_category_id is null and amount <> 0;

create index transaction_dividend_idx
    on transaction (account_id)
    where type = 'dividend';

create index transaction_booked_before_spent_idx
    on transaction (account_id)
    where booked_on < spent_on;

-- Batch UTC-midnight lookups using multi-column index scans, falling back to backward
-- index seeks only on misses (weekends, holidays, or non-midnight timestamps).
create or replace function fx_grid(p_days date[], p_currencies text[] default null)
returns table (as_of date, currency text, instrument_id uuid, rate numeric)
language plpgsql
stable
rows 10000
set plan_cache_mode = force_custom_plan
as $$
#variable_conflict use_column
declare
    v_n int := coalesce(array_length(p_days, 1), 0);
    v_base text;
    v_ts_arr timestamptz[];
    v_foreign_ids uuid[];
begin
    if v_n = 0 then
        return;
    end if;

    select s.base_currency into v_base from app_settings s where s.id = 1;

    if v_n <= 4 then
        return query
        with dates as (
            select distinct d as as_of from unnest(p_days) d
        ),
        currencies as (
            select i.id, i.currency
            from instrument i
            where i.kind = 'cash'
              and (p_currencies is null or i.currency = any(p_currencies))
            union all
            select null::uuid, v_base
            where v_base is not null
              and (p_currencies is null or v_base = any(p_currencies))
              and not exists (
                  select 1 from instrument i
                  where i.kind = 'cash' and i.currency = v_base
              )
        )
        select d.as_of, cu.currency, cu.id,
               case when cu.currency = v_base then 1::numeric
                    else p.unit_price
               end
        from dates d
        cross join currencies cu
        left join lateral (
            select p.unit_price
            from price p
            where cu.currency is distinct from v_base
              and p.instrument_id = cu.id
              and p.ts < ((d.as_of + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) p on true;
    else
        select array(select distinct (d::timestamp at time zone 'UTC') from unnest(p_days) d)
          into v_ts_arr;
        select array(
            select i.id
            from instrument i
            where i.kind = 'cash'
              and (p_currencies is null or i.currency = any(p_currencies))
              and i.currency is distinct from v_base
        ) into v_foreign_ids;

        return query
        with dates as materialized (
            select distinct d as as_of from unnest(p_days) d
        ),
        currencies as materialized (
            select i.id, i.currency
            from instrument i
            where i.kind = 'cash'
              and (p_currencies is null or i.currency = any(p_currencies))
            union all
            select null::uuid, v_base
            where v_base is not null
              and (p_currencies is null or v_base = any(p_currencies))
              and not exists (
                  select 1 from instrument i
                  where i.kind = 'cash' and i.currency = v_base
              )
        ),
        foreign_cu as materialized (
            select cu.id, cu.currency
            from currencies cu
            where cu.currency is distinct from v_base
        ),
        exact_px as materialized (
            select p.instrument_id, cu.currency, (p.ts at time zone 'UTC')::date as as_of, p.unit_price
            from price p
            join foreign_cu cu on cu.id = p.instrument_id
            where p.instrument_id = any(v_foreign_ids)
              and p.ts = any(v_ts_arr)
        ),
        misses as (
            select cu.id as instrument_id, cu.currency, d.as_of
            from foreign_cu cu
            cross join dates d
            where not exists (
                select 1 from exact_px ep
                where ep.instrument_id = cu.id and ep.as_of = d.as_of
            )
        )
        select ep.as_of, ep.currency, ep.instrument_id, ep.unit_price
        from exact_px ep
        union all
        select m.as_of, m.currency, m.instrument_id, p.unit_price
        from misses m
        left join lateral (
            select p.unit_price
            from price p
            where p.instrument_id = m.instrument_id
              and p.ts < ((m.as_of + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) p on true
        union all
        select d.as_of, cu.currency, cu.id, 1::numeric
        from dates d
        cross join currencies cu
        where cu.currency = v_base;
    end if;
end
$$;

-- Scope FX lookups to the currencies this user's holdings, accounts and prices actually use,
-- and use multi-column index scans for exact UTC-midnight prices before falling back on misses.
create or replace function valuation_grid(p_user uuid, p_days date[])
returns table (as_of date, instrument_id uuid, kind text, currency text, unit_value numeric)
language plpgsql
stable
rows 10000
set plan_cache_mode = force_custom_plan
as $$
#variable_conflict use_column
declare
    v_n int := coalesce(array_length(p_days, 1), 0);
    v_ts_arr timestamptz[];
    v_held_ids uuid[];
begin
    if v_n = 0 then
        return;
    end if;

    if v_n <= 4 then
        return query
        with held as materialized (
            select distinct i.id, i.kind, i.currency
            from instrument i
            join holding h    on h.instrument_id = i.id
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = p_user and i.kind <> 'cash'
        ),
        lp as materialized (
            select d.as_of, i.id, i.kind, i.currency, p.unit_price,
                   p.currency as price_currency
            from (select distinct unnest(p_days) as as_of) d
            cross join held i
            left join lateral (
                select p.unit_price, p.currency
                from price p
                where p.instrument_id = i.id
                  and p.ts < ((d.as_of + 1)::timestamp at time zone 'UTC')
                order by p.ts desc
                limit 1
            ) p on true
        ),
        needed_currencies as (
            select array(
                select distinct cur from (
                    select u.currency as cur from users u where u.id = p_user
                    union all
                    select a.currency from account a join connection c on c.id = a.connection_id where c.user_id = p_user
                    union all
                    select i.currency
                    from holding h
                    join account a on a.id = h.account_id
                    join connection c on c.id = a.connection_id
                    join instrument i on i.id = h.instrument_id
                    where c.user_id = p_user and i.kind = 'cash'
                    union all
                    select lp.price_currency from lp where lp.price_currency is not null
                ) cur_all
                where cur is not null
            ) as arr
        ),
        fx as materialized (
            select * from fx_grid(p_days, (select arr from needed_currencies))
        )
        select lp.as_of, lp.id, lp.kind, lp.currency, lp.unit_price * quote.rate
        from lp
        left join fx quote on quote.as_of = lp.as_of and quote.currency = lp.price_currency
        union all
        select fx.as_of, fx.instrument_id, 'cash', fx.currency, fx.rate
        from fx;
    else
        select array(select distinct (d::timestamp at time zone 'UTC') from unnest(p_days) d)
          into v_ts_arr;
        select array(
            select distinct i.id
            from instrument i
            join holding h    on h.instrument_id = i.id
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = p_user and i.kind <> 'cash'
        ) into v_held_ids;

        return query
        with dates as materialized (
            select distinct d as as_of from unnest(p_days) d
        ),
        held as materialized (
            select i.id, i.kind, i.currency
            from instrument i
            where i.id = any(v_held_ids)
        ),
        exact_px as materialized (
            select i.id, i.kind, i.currency, (p.ts at time zone 'UTC')::date as as_of,
                   p.unit_price, p.currency as price_currency
            from price p
            join held i on i.id = p.instrument_id
            where p.instrument_id = any(v_held_ids)
              and p.ts = any(v_ts_arr)
        ),
        misses as (
            select i.id, i.kind, i.currency, d.as_of
            from held i
            cross join dates d
            where not exists (
                select 1 from exact_px ep
                where ep.id = i.id and ep.as_of = d.as_of
            )
        ),
        lp as materialized (
            select ep.as_of, ep.id, ep.kind, ep.currency, ep.unit_price, ep.price_currency
            from exact_px ep
            union all
            select m.as_of, m.id, m.kind, m.currency, p.unit_price, p.currency
            from misses m
            left join lateral (
                select p.unit_price, p.currency
                from price p
                where p.instrument_id = m.id
                  and p.ts < ((m.as_of + 1)::timestamp at time zone 'UTC')
                order by p.ts desc
                limit 1
            ) p on true
        ),
        needed_currencies as (
            select array(
                select distinct cur from (
                    select u.currency as cur from users u where u.id = p_user
                    union all
                    select a.currency from account a join connection c on c.id = a.connection_id where c.user_id = p_user
                    union all
                    select i.currency
                    from holding h
                    join account a on a.id = h.account_id
                    join connection c on c.id = a.connection_id
                    join instrument i on i.id = h.instrument_id
                    where c.user_id = p_user and i.kind = 'cash'
                    union all
                    select lp.price_currency from lp where lp.price_currency is not null
                ) cur_all
                where cur is not null
            ) as arr
        ),
        fx as materialized (
            select * from fx_grid(p_days, (select arr from needed_currencies))
        )
        select lp.as_of, lp.id, lp.kind, lp.currency, lp.unit_price * quote.rate
        from lp
        left join fx quote on quote.as_of = lp.as_of and quote.currency = lp.price_currency
        union all
        select fx.as_of, fx.instrument_id, 'cash', fx.currency, fx.rate
        from fx;
    end if;
end
$$;

-- Cumulative lot intervals replace the holdings * days * lots Cartesian join, and cash
-- point lookups are skipped completely when no cash holding is requested.
create or replace function lot_basis(p_holding_ids uuid[], p_days date[])
returns table (holding_id uuid, as_of date, mean_price numeric,
               explained_qty numeric, basis numeric, realised numeric)
language plpgsql
stable
rows 10000
set plan_cache_mode = force_custom_plan
as $$
#variable_conflict use_column
declare
    v_n int := coalesce(array_length(p_days, 1), 0);
    v_cash_ids uuid[];
begin
    if v_n = 0 or coalesce(array_length(p_holding_ids, 1), 0) = 0 then
        return;
    end if;

    select array(
        select h.id
        from holding h
        join instrument i on i.id = h.instrument_id
        where h.id = any(p_holding_ids) and i.kind = 'cash'
    ) into v_cash_ids;

    if v_n <= 4 then
        return query
        with ids as materialized (
            select distinct u as holding_id from unnest(p_holding_ids) u
        ),
        days as materialized (
            select distinct d as as_of from unnest(p_days) d
        ),
        mu as materialized (
            select l.holding_id,
                   sum(l.quantity * l.unit_price + l.fee) / nullif(sum(l.quantity), 0) as mean_price
            from lot l
            join ids on ids.holding_id = l.holding_id
            where l.side = 'buy'
            group by l.holding_id
        ),
        anchor as materialized (
            select ids.holding_id,
                   h.quantity as held,
                   h.cost_basis as provider_basis,
                   i.kind = 'cash' as is_cash,
                   coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end), 0) as explained_now
            from ids
            join holding h    on h.id = ids.holding_id
            join instrument i on i.id = h.instrument_id
            left join lot l   on l.holding_id = ids.holding_id
            group by ids.holding_id, h.quantity, h.cost_basis, i.kind
        ),
        cash_day as (
            select a.holding_id, d.as_of, hp.quantity
            from anchor a
            cross join days d
            left join lateral (
                select q.quantity
                from (
                    (select hs.as_of, hs.quantity from holding_snapshot hs
                     where hs.holding_id = a.holding_id and hs.as_of <= d.as_of
                     order by hs.as_of desc limit 1)
                    union all
                    (select hb.as_of, hb.quantity from holding_backfill hb
                     where hb.holding_id = a.holding_id and hb.as_of <= d.as_of
                     order by hb.as_of desc limit 1)
                ) q
                order by q.as_of desc
                limit 1
            ) hp on true
            where a.is_cash
        ),
        per_day as (
            select l.holding_id,
                   d.as_of,
                   coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end)
                            filter (where l.acquired_on <= d.as_of), 0) as explained_qty,
                   coalesce(sum(l.quantity * (l.unit_price - m.mean_price) - l.fee)
                            filter (where l.side = 'sell' and l.acquired_on <= d.as_of), 0) as realised
            from lot l
            join ids on ids.holding_id = l.holding_id
            cross join days d
            left join mu m on m.holding_id = l.holding_id
            group by l.holding_id, d.as_of
        )
        select a.holding_id,
               d.as_of,
               m.mean_price,
               coalesce(p.explained_qty, 0),
               case
                   when a.is_cash then coalesce(cd.quantity, a.provider_basis)
                   when m.mean_price is null then a.provider_basis
                   when a.explained_now = a.held then m.mean_price * coalesce(p.explained_qty, 0)
                   else m.mean_price * coalesce(p.explained_qty, 0)
                        + (a.provider_basis - m.mean_price * a.explained_now)
               end,
               coalesce(p.realised, 0)
        from anchor a
        cross join days d
        left join mu m on m.holding_id = a.holding_id
        left join per_day p on p.holding_id = a.holding_id and p.as_of = d.as_of
        left join cash_day cd on cd.holding_id = a.holding_id and cd.as_of = d.as_of;
    elsif coalesce(array_length(v_cash_ids, 1), 0) = 0 then
        return query
        with ids as materialized (
            select distinct u as holding_id from unnest(p_holding_ids) u
        ),
        days as materialized (
            select distinct d as as_of from unnest(p_days) d
        ),
        mu as materialized (
            select l.holding_id,
                   sum(l.quantity * l.unit_price + l.fee) / nullif(sum(l.quantity), 0) as mean_price
            from lot l
            join ids on ids.holding_id = l.holding_id
            where l.side = 'buy'
            group by l.holding_id
        ),
        anchor as materialized (
            select ids.holding_id,
                   h.quantity as held,
                   h.cost_basis as provider_basis,
                   coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end), 0) as explained_now
            from ids
            join holding h  on h.id = ids.holding_id
            left join lot l on l.holding_id = ids.holding_id
            group by ids.holding_id, h.quantity, h.cost_basis
        ),
        lot_days as (
            select l.holding_id,
                   l.acquired_on as day,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as qty_delta,
                   sum(l.quantity * (l.unit_price - m.mean_price) - l.fee)
                       filter (where l.side = 'sell') as realised_delta
            from lot l
            join ids on ids.holding_id = l.holding_id
            left join mu m on m.holding_id = l.holding_id
            group by l.holding_id, l.acquired_on
        ),
        intervals as materialized (
            select holding_id,
                   day as from_day,
                   lead(day) over (partition by holding_id order by day) as to_day,
                   sum(qty_delta) over (partition by holding_id order by day) as explained_qty,
                   coalesce(sum(realised_delta) over (partition by holding_id order by day), 0) as realised
            from lot_days
        )
        select a.holding_id,
               d.as_of,
               m.mean_price,
               coalesce(iv.explained_qty, 0),
               case
                   when m.mean_price is null then a.provider_basis
                   when a.explained_now = a.held then m.mean_price * coalesce(iv.explained_qty, 0)
                   else m.mean_price * coalesce(iv.explained_qty, 0)
                        + (a.provider_basis - m.mean_price * a.explained_now)
               end,
               coalesce(iv.realised, 0)
        from anchor a
        cross join days d
        left join mu m on m.holding_id = a.holding_id
        left join intervals iv
          on iv.holding_id = a.holding_id
         and d.as_of >= iv.from_day
         and (iv.to_day is null or d.as_of < iv.to_day);
    else
        return query
        with ids as materialized (
            select distinct u as holding_id from unnest(p_holding_ids) u
        ),
        days as materialized (
            select distinct d as as_of from unnest(p_days) d
        ),
        mu as materialized (
            select l.holding_id,
                   sum(l.quantity * l.unit_price + l.fee) / nullif(sum(l.quantity), 0) as mean_price
            from lot l
            join ids on ids.holding_id = l.holding_id
            where l.side = 'buy'
            group by l.holding_id
        ),
        anchor as materialized (
            select ids.holding_id,
                   h.quantity as held,
                   h.cost_basis as provider_basis,
                   i.kind = 'cash' as is_cash,
                   coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end), 0) as explained_now
            from ids
            join holding h    on h.id = ids.holding_id
            join instrument i on i.id = h.instrument_id
            left join lot l   on l.holding_id = ids.holding_id
            group by ids.holding_id, h.quantity, h.cost_basis, i.kind
        ),
        cash_exact as materialized (
            select hs.holding_id, hs.as_of, hs.quantity
            from holding_snapshot hs
            where hs.holding_id = any(v_cash_ids)
              and hs.as_of = any(p_days)
            union all
            select hb.holding_id, hb.as_of, hb.quantity
            from holding_backfill hb
            where hb.holding_id = any(v_cash_ids)
              and hb.as_of = any(p_days)
        ),
        cash_misses as (
            select ci.holding_id, d.as_of
            from unnest(v_cash_ids) ci(holding_id)
            cross join days d
            where not exists (
                select 1 from cash_exact ce
                where ce.holding_id = ci.holding_id and ce.as_of = d.as_of
            )
        ),
        cash_day as materialized (
            select ce.holding_id, ce.as_of, ce.quantity from cash_exact ce
            union all
            select cm.holding_id, cm.as_of, hp.quantity
            from cash_misses cm
            left join lateral (
                select q.quantity
                from (
                    (select hs.as_of, hs.quantity from holding_snapshot hs
                     where hs.holding_id = cm.holding_id and hs.as_of <= cm.as_of
                     order by hs.as_of desc limit 1)
                    union all
                    (select hb.as_of, hb.quantity from holding_backfill hb
                     where hb.holding_id = cm.holding_id and hb.as_of <= cm.as_of
                     order by hb.as_of desc limit 1)
                ) q
                order by q.as_of desc
                limit 1
            ) hp on true
        ),
        lot_days as (
            select l.holding_id,
                   l.acquired_on as day,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as qty_delta,
                   sum(l.quantity * (l.unit_price - m.mean_price) - l.fee)
                       filter (where l.side = 'sell') as realised_delta
            from lot l
            join ids on ids.holding_id = l.holding_id
            left join mu m on m.holding_id = l.holding_id
            group by l.holding_id, l.acquired_on
        ),
        intervals as materialized (
            select holding_id,
                   day as from_day,
                   lead(day) over (partition by holding_id order by day) as to_day,
                   sum(qty_delta) over (partition by holding_id order by day) as explained_qty,
                   coalesce(sum(realised_delta) over (partition by holding_id order by day), 0) as realised
            from lot_days
        )
        select a.holding_id,
               d.as_of,
               m.mean_price,
               coalesce(iv.explained_qty, 0),
               case
                   when a.is_cash then coalesce(cd.quantity, a.provider_basis)
                   when m.mean_price is null then a.provider_basis
                   when a.explained_now = a.held then m.mean_price * coalesce(iv.explained_qty, 0)
                   else m.mean_price * coalesce(iv.explained_qty, 0)
                        + (a.provider_basis - m.mean_price * a.explained_now)
               end,
               coalesce(iv.realised, 0)
        from anchor a
        cross join days d
        left join mu m on m.holding_id = a.holding_id
        left join intervals iv
          on iv.holding_id = a.holding_id
         and d.as_of >= iv.from_day
         and (iv.to_day is null or d.as_of < iv.to_day)
        left join cash_day cd on cd.holding_id = a.holding_id and cd.as_of = d.as_of;
    end if;
end
$$;

-- Pass only non-cash holdings to `lot_basis` (a cash holding's basis is its own point quantity),
-- keep the reporting rate on `dates`, and use multi-column index scans for snapshot/backfill lookups.
create or replace function holding_day_values(p_user uuid, p_days date[])
returns table (holding_id uuid, account_id uuid, as_of date, value numeric, invested numeric,
               account_rate numeric, reporting_rate numeric, fx_missing boolean)
language plpgsql
stable
rows 10000
set plan_cache_mode = force_custom_plan
as $$
#variable_conflict use_column
declare
    v_n int := coalesce(array_length(p_days, 1), 0);
    v_rep_currency text;
    v_all_holding_ids uuid[];
    v_sec_holding_ids uuid[];
begin
    if v_n = 0 then
        return;
    end if;

    select u.currency into v_rep_currency from users u where u.id = p_user;

    select array_agg(h.id),
           coalesce(array_agg(h.id) filter (where i.kind <> 'cash'), '{}'::uuid[])
      into v_all_holding_ids, v_sec_holding_ids
      from holding h
      join account a    on a.id = h.account_id
      join connection c on c.id = a.connection_id
      join instrument i on i.id = h.instrument_id
     where c.user_id = p_user;

    if coalesce(array_length(v_all_holding_ids, 1), 0) = 0 then
        return;
    end if;

    if v_n <= 4 then
        return query
        with user_holdings as materialized (
            select h.id as holding_id, h.account_id, h.instrument_id,
                   a.currency as account_currency, i.kind = 'cash' as is_cash
            from holding h
            join account a    on a.id = h.account_id
            join instrument i on i.id = h.instrument_id
            where h.id = any(v_all_holding_ids)
        ),
        grid as materialized (
            select * from valuation_grid(p_user, p_days)
        ),
        fx as materialized (
            select g.as_of, g.currency, g.unit_value from grid g where g.kind = 'cash'
        ),
        dates as materialized (
            select d.as_of, r.unit_value as reporting_rate
            from (select distinct unnest(p_days) as as_of) d
            left join fx r on r.as_of = d.as_of and r.currency = v_rep_currency
        ),
        lb as materialized (
            select * from lot_basis(v_sec_holding_ids, p_days)
        )
        select uh.holding_id, uh.account_id, d.as_of, v.value, v.invested,
               afx.unit_value, d.reporting_rate, v.fx_missing
        from dates d
        cross join user_holdings uh
        join grid uv      on uv.instrument_id = uh.instrument_id and uv.as_of = d.as_of
        left join fx afx  on afx.as_of = d.as_of and afx.currency = uh.account_currency
        left join lb      on lb.holding_id = uh.holding_id and lb.as_of = d.as_of
        join lateral (
            select q.quantity, q.value
            from (
                (select hs.as_of, hs.quantity, hs.value from holding_snapshot hs
                 where hs.holding_id = uh.holding_id and hs.as_of <= d.as_of
                 order by hs.as_of desc limit 1)
                union all
                (select hb.as_of, hb.quantity, hb.value from holding_backfill hb
                 where hb.holding_id = uh.holding_id and hb.as_of <= d.as_of
                 order by hb.as_of desc limit 1)
            ) q
            order by q.as_of desc
            limit 1
        ) snap on true
        cross join lateral holding_valuation(
            snap.quantity, uv.unit_value, snap.value,
            case when uh.is_cash then snap.quantity else lb.basis end,
            afx.unit_value, d.reporting_rate
        ) v;
    else
        return query
        with user_holdings as materialized (
            select h.id as holding_id, h.account_id, h.instrument_id,
                   a.currency as account_currency, i.kind = 'cash' as is_cash
            from holding h
            join account a    on a.id = h.account_id
            join instrument i on i.id = h.instrument_id
            where h.id = any(v_all_holding_ids)
        ),
        grid as materialized (
            select * from valuation_grid(p_user, p_days)
        ),
        fx as materialized (
            select g.as_of, g.currency, g.unit_value from grid g where g.kind = 'cash'
        ),
        dates as materialized (
            select d.as_of, r.unit_value as reporting_rate
            from (select distinct unnest(p_days) as as_of) d
            left join fx r on r.as_of = d.as_of and r.currency = v_rep_currency
        ),
        exact_pts as materialized (
            select hs.holding_id, hs.as_of, hs.quantity, hs.value
            from holding_snapshot hs
            where hs.holding_id = any(v_all_holding_ids)
              and hs.as_of = any(p_days)
            union all
            select hb.holding_id, hb.as_of, hb.quantity, hb.value
            from holding_backfill hb
            where hb.holding_id = any(v_all_holding_ids)
              and hb.as_of = any(p_days)
        ),
        misses as (
            select uh.holding_id, d.as_of
            from user_holdings uh
            cross join dates d
            where not exists (
                select 1 from exact_pts ep
                where ep.holding_id = uh.holding_id and ep.as_of = d.as_of
            )
        ),
        snaps as (
            select ep.holding_id, ep.as_of, ep.quantity, ep.value from exact_pts ep
            union all
            select m.holding_id, m.as_of, fb.quantity, fb.value
            from misses m
            join lateral (
                select q.quantity, q.value
                from (
                    (select hs.as_of, hs.quantity, hs.value from holding_snapshot hs
                     where hs.holding_id = m.holding_id and hs.as_of <= m.as_of
                     order by hs.as_of desc limit 1)
                    union all
                    (select hb.as_of, hb.quantity, hb.value from holding_backfill hb
                     where hb.holding_id = m.holding_id and hb.as_of <= m.as_of
                     order by hb.as_of desc limit 1)
                ) q
                order by q.as_of desc
                limit 1
            ) fb on true
        ),
        lb as (
            select * from lot_basis(v_sec_holding_ids, p_days)
        )
        select uh.holding_id, uh.account_id, d.as_of, v.value, v.invested,
               afx.unit_value, d.reporting_rate, v.fx_missing
        from snaps snap
        join user_holdings uh on uh.holding_id = snap.holding_id
        join dates d          on d.as_of = snap.as_of
        join grid uv          on uv.instrument_id = uh.instrument_id and uv.as_of = d.as_of
        left join fx afx      on afx.as_of = d.as_of and afx.currency = uh.account_currency
        left join lb          on lb.holding_id = uh.holding_id and lb.as_of = d.as_of
        cross join lateral holding_valuation(
            snap.quantity, uv.unit_value, snap.value,
            case when uh.is_cash then snap.quantity else lb.basis end,
            afx.unit_value, d.reporting_rate
        ) v;
    end if;
end
$$;

-- Remove the redundant `account` self-join from `budget_transaction_rows`.
create or replace function budget_transaction_rows(p_user uuid, p_threshold numeric)
returns setof budget_transaction_row
language sql stable as $$
    select t.id, t.spent_on, t.type, t.description, t.amount,
           'cash'::text, null::text, null::numeric, null::numeric, null::numeric,
           a.id, a.name, a.color, a.currency,
           t.budget_category_id, bc.name, bc.default_key, bc.color, bc.icon, bc.kind,
           t.category_source, t.category_confidence,
           coalesce(budget_needs_review(t.category_source, t.category_reviewed_at,
                                        t.category_confidence, bc.kind, p_threshold), false),
           t.checked_at is not null,
           t.transfer_pair_id is not null,
           budget_orphan_transfer(t.category_source, t.transfer_pair_id),
           coalesce(bc.system_key = 'internal_transfer', false),
           null::text, null::text, null::text
    from transaction t
    join account a    on a.id = t.account_id
    join connection c on c.id = a.connection_id
    left join budget_category bc on bc.id = t.budget_category_id
    where c.user_id = p_user
      and not budget_investment_leg(t.type)

    union all

    select l.id, l.acquired_on, l.side, null::text,
           lot_cash_amount(l.side, l.quantity, l.unit_price, l.fee),
           'lot'::text,
           coalesce(i.symbol, i.meta->>'yahoo_symbol', i.isin, i.name),
           l.quantity, l.unit_price, l.fee,
           a.id, a.name, a.color, a.currency,
           null::uuid, null::text, null::text, null::text, null::text, null::text,
           null::text, null::numeric, false, false, false, false, false,
           i.kind, i.isin, i.symbol
    from lot l
    join holding h    on h.id = l.holding_id
    join instrument i on i.id = h.instrument_id
    join account a    on a.id = h.account_id
    join connection c on c.id = a.connection_id
    where c.user_id = p_user
$$;

-- Plan each filter combination from its actual arguments so unset filters drop out and
-- search/review/date/tag predicates can use their indexes instead of falling back to a generic plan.
-- Optional paging runs inside the query so the first page does not materialise the full ledger.
drop function budget_transaction_matches(
    uuid, numeric, text, uuid, date, date, text, uuid[], uuid[], boolean, boolean, boolean);

create function budget_transaction_matches(
    p_user uuid, p_threshold numeric, p_search text, p_account uuid,
    p_from date, p_to date, p_bucket text, p_categories uuid[], p_tags uuid[],
    p_uncategorized boolean, p_needs_review boolean, p_include_transfers boolean,
    p_limit bigint default null, p_offset bigint default 0)
returns setof budget_transaction_row
language plpgsql
stable
rows 500
set plan_cache_mode = force_custom_plan
as $$
begin
    if p_limit is not null then
        return query
        select r.*
        from budget_transaction_rows(p_user, p_threshold) r
        where (p_search is null
               or r.description ilike '%' || p_search || '%'
               or r.ticker ilike '%' || p_search || '%')
          and (p_account is null or r.account_id = p_account)
          and (p_from is null or r.day >= p_from)
          and (p_to is null or r.day <= p_to)
          and (p_bucket = 'all'
               or (p_bucket = 'in'   and r.source = 'cash' and r.amount > 0)
               or (p_bucket = 'out'  and r.source = 'cash' and r.amount < 0)
               or (p_bucket = 'lots' and r.source = 'lot'))
          and (cardinality(p_categories) = 0 or r.category_id = any(p_categories))
          and (not p_uncategorized or (r.source = 'cash' and r.category_id is null))
          and (not p_needs_review or r.needs_review)
          and (cardinality(p_tags) = 0
               or (select count(distinct tt.tag_id)
                     from budget_transaction_tag tt
                    where tt.transaction_id = r.id
                      and tt.tag_id = any(p_tags)) = cardinality(p_tags))
          and (p_include_transfers or not r.is_internal_transfer)
        order by r.day desc, r.id
        limit p_limit offset p_offset;
    else
        return query
        select r.*
        from budget_transaction_rows(p_user, p_threshold) r
        where (p_search is null
               or r.description ilike '%' || p_search || '%'
               or r.ticker ilike '%' || p_search || '%')
          and (p_account is null or r.account_id = p_account)
          and (p_from is null or r.day >= p_from)
          and (p_to is null or r.day <= p_to)
          and (p_bucket = 'all'
               or (p_bucket = 'in'   and r.source = 'cash' and r.amount > 0)
               or (p_bucket = 'out'  and r.source = 'cash' and r.amount < 0)
               or (p_bucket = 'lots' and r.source = 'lot'))
          and (cardinality(p_categories) = 0 or r.category_id = any(p_categories))
          and (not p_uncategorized or (r.source = 'cash' and r.category_id is null))
          and (not p_needs_review or r.needs_review)
          and (cardinality(p_tags) = 0
               or (select count(distinct tt.tag_id)
                     from budget_transaction_tag tt
                    where tt.transaction_id = r.id
                      and tt.tag_id = any(p_tags)) = cardinality(p_tags))
          and (p_include_transfers or not r.is_internal_transfer);
    end if;
end
$$;
