-- Covering indexes and algorithmic rewrites for valuation, lot basis, FX grid, and budget paging.
-- Behaviour and return shapes are unchanged.

alter table price
    drop constraint price_instrument_id_ts_key,
    add constraint price_instrument_id_ts_key
        unique (instrument_id, ts) include (unit_price, currency);

alter table holding_snapshot
    drop constraint holding_snapshot_holding_id_as_of_key,
    add constraint holding_snapshot_holding_id_as_of_key
        unique (holding_id, as_of) include (quantity, value);

create index transaction_spent_on_id_idx
    on transaction (spent_on desc, id)
    where not budget_investment_leg(type);

create index lot_acquired_on_id_idx
    on lot (acquired_on desc, id);

create index budget_transaction_tag_tag_txn_idx
    on budget_transaction_tag (tag_id, transaction_id);
drop index budget_transaction_tag_tag_idx;

create index transaction_transfer_candidates_idx
    on transaction (account_id, spent_on)
    where type = 'transfer' and amount <> 0;

create or replace function day_lower_bound_table(p_days date[])
returns int[]
language plpgsql
immutable
as $$
declare
    v_nd int := coalesce(array_length(p_days, 1), 0);
    v_min date;
    v_max date;
    v_span int;
    v_lb int[];
    v_k int;
    v_off int;
    v_cur int;
begin
    if v_nd = 0 then
        return '{}'::int[];
    end if;
    v_min := p_days[1];
    v_max := p_days[v_nd];
    v_span := (v_max - v_min) + 1;
    v_lb := array_fill(v_nd + 1, array[v_span]);
    v_cur := 1;
    for v_k in 1..v_nd loop
        v_off := (p_days[v_k] - v_min) + 1;
        while v_cur <= v_off loop
            v_lb[v_cur] := v_k;
            v_cur := v_cur + 1;
        end loop;
    end loop;
    return v_lb;
end
$$;

-- Cached-plan single-day helpers: no `force_custom_plan`, so single-day reads
-- (`accounts`, `holdings`, `returns`, `lot_suggest`) reuse their optimal index plans.
create or replace function fx_grid_day(p_day date, p_currencies text[] default null)
returns table (as_of date, currency text, instrument_id uuid, rate numeric)
language sql
stable
rows 20
as $$
    with base as (
        select s.base_currency as code from app_settings s where s.id = 1
    ),
    currencies as (
        select i.id, i.currency
        from instrument i
        where i.kind = 'cash'
          and (p_currencies is null or i.currency = any(p_currencies))
        union all
        select null::uuid, b.code
        from base b
        where b.code is not null
          and (p_currencies is null or b.code = any(p_currencies))
          and not exists (
              select 1 from instrument i
              where i.kind = 'cash' and i.currency = b.code
          )
    )
    select p_day, cu.currency, cu.id,
           case when cu.currency = b.code then 1::numeric
                else p.unit_price
           end
    from currencies cu
    left join base b on true
    left join lateral (
        select p.unit_price
        from price p
        where cu.currency is distinct from b.code
          and p.instrument_id = cu.id
          and p.ts < ((p_day + 1)::timestamp at time zone 'UTC')
        order by p.ts desc
        limit 1
    ) p on true
$$;

create or replace function valuation_grid_day(p_user uuid, p_day date)
returns table (as_of date, instrument_id uuid, kind text, currency text, unit_value numeric)
language sql
stable
rows 100
as $$
    with held as materialized (
        select distinct i.id, i.kind, i.currency
        from instrument i
        join holding h    on h.instrument_id = i.id
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        where c.user_id = p_user and i.kind <> 'cash'
    ),
    lp as materialized (
        select i.id, i.kind, i.currency, p.unit_price, p.currency as price_currency
        from held i
        left join lateral (
            select p.unit_price, p.currency
            from price p
            where p.instrument_id = i.id
              and p.ts < ((p_day + 1)::timestamp at time zone 'UTC')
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
        select * from fx_grid_day(p_day, (select arr from needed_currencies))
    )
    select p_day, lp.id, lp.kind, lp.currency, lp.unit_price * quote.rate
    from lp
    left join fx quote on quote.currency = lp.price_currency
    union all
    select p_day, fx.instrument_id, 'cash', fx.currency, fx.rate
    from fx
$$;

create or replace function lot_basis_day(p_holding_ids uuid[], p_day date)
returns table (holding_id uuid, as_of date, mean_price numeric,
               explained_qty numeric, basis numeric, realised numeric)
language sql
stable
rows 100
as $$
    with ids as materialized (
        select distinct u as holding_id from unnest(p_holding_ids) u
    ),
    lot_agg as materialized (
        select l.holding_id,
               sum(l.quantity * l.unit_price + l.fee) filter (where l.side = 'buy')
                 / nullif(sum(l.quantity) filter (where l.side = 'buy'), 0) as mean_price,
               coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end), 0) as explained_now,
               coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end)
                        filter (where l.acquired_on <= p_day), 0) as explained_qty,
               sum(l.quantity * l.unit_price - l.fee)
                   filter (where l.side = 'sell' and l.acquired_on <= p_day) as sell_proceeds,
               sum(l.quantity)
                   filter (where l.side = 'sell' and l.acquired_on <= p_day) as sell_qty
        from lot l
        where l.holding_id = any(p_holding_ids)
        group by l.holding_id
    ),
    anchor as (
        select ids.holding_id,
               h.quantity as held,
               h.cost_basis as provider_basis,
               i.kind = 'cash' as is_cash,
               la.mean_price,
               coalesce(la.explained_now, 0) as explained_now,
               coalesce(la.explained_qty, 0) as explained_qty,
               coalesce(la.sell_proceeds - la.sell_qty * la.mean_price, 0) as realised
        from ids
        join holding h    on h.id = ids.holding_id
        join instrument i on i.id = h.instrument_id
        left join lot_agg la on la.holding_id = ids.holding_id
    )
    select a.holding_id,
           p_day,
           a.mean_price,
           a.explained_qty,
           case
               when a.is_cash then coalesce(hp.quantity, a.provider_basis)
               when a.mean_price is null then a.provider_basis
               when a.explained_now = a.held then a.mean_price * a.explained_qty
               else a.mean_price * a.explained_qty
                    + (a.provider_basis - a.mean_price * a.explained_now)
           end,
           a.realised
    from anchor a
    left join lateral (
        select q.quantity
        from (
            (select hs.as_of, hs.quantity from holding_snapshot hs
             where a.is_cash and hs.holding_id = a.holding_id and hs.as_of <= p_day
             order by hs.as_of desc limit 1)
            union all
            (select hb.as_of, hb.quantity from holding_backfill hb
             where a.is_cash and hb.holding_id = a.holding_id and hb.as_of <= p_day
             order by hb.as_of desc limit 1)
        ) q
        order by q.as_of desc
        limit 1
    ) hp on a.is_cash
$$;

create or replace function holding_day_values_day(p_user uuid, p_day date)
returns table (holding_id uuid, account_id uuid, as_of date, value numeric, invested numeric,
               account_rate numeric, reporting_rate numeric, fx_missing boolean)
language sql
stable
rows 100
as $$
    with user_holdings as materialized (
        select h.id as holding_id, h.account_id, h.instrument_id,
               a.currency as account_currency, i.kind = 'cash' as is_cash
        from holding h
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        join instrument i on i.id = h.instrument_id
        where c.user_id = p_user
    ),
    grid as materialized (
        select * from valuation_grid_day(p_user, p_day)
    ),
    fx as materialized (
        select g.currency, g.unit_value from grid g where g.kind = 'cash'
    ),
    rep as materialized (
        select r.unit_value as reporting_rate
        from users u
        left join fx r on r.currency = u.currency
        where u.id = p_user
    ),
    lb as materialized (
        select * from lot_basis_day(
            array(select uh.holding_id from user_holdings uh where not uh.is_cash),
            p_day
        )
    )
    select uh.holding_id, uh.account_id, p_day, v.value, v.invested,
           afx.unit_value, rep.reporting_rate, v.fx_missing
    from user_holdings uh
    join grid uv     on uv.instrument_id = uh.instrument_id
    left join fx afx on afx.currency = uh.account_currency
    left join rep    on true
    left join lb     on lb.holding_id = uh.holding_id
    join lateral (
        select q.quantity, q.value
        from (
            (select hs.as_of, hs.quantity, hs.value from holding_snapshot hs
             where hs.holding_id = uh.holding_id and hs.as_of <= p_day
             order by hs.as_of desc limit 1)
            union all
            (select hb.as_of, hb.quantity, hb.value from holding_backfill hb
             where hb.holding_id = uh.holding_id and hb.as_of <= p_day
             order by hb.as_of desc limit 1)
        ) q
        order by q.as_of desc
        limit 1
    ) snap on true
    cross join lateral holding_valuation(
        snap.quantity, uv.unit_value, snap.value,
        case when uh.is_cash then snap.quantity else lb.basis end,
        afx.unit_value, rep.reporting_rate
    ) v
$$;

create or replace function fx_grid(p_days date[], p_currencies text[] default null)
returns table (as_of date, currency text, instrument_id uuid, rate numeric)
language plpgsql
stable
rows 5000
set plan_cache_mode = force_custom_plan
as $$
#variable_conflict use_column
declare
    v_n int := coalesce(array_length(p_days, 1), 0);
    v_base text;
    v_foreign_ids uuid[];
    v_probe_ts timestamptz[];
    v_has_weekend boolean;
begin
    if v_n = 0 then
        return;
    end if;

    if v_n = 1 then
        return query select * from fx_grid_day(p_days[1], p_currencies);
        return;
    end if;

    select s.base_currency into v_base from app_settings s where s.id = 1;

    select array(
        select i.id
        from instrument i
        where i.kind = 'cash'
          and (p_currencies is null or i.currency = any(p_currencies))
          and i.currency is distinct from v_base
    ) into v_foreign_ids;

    if coalesce(array_length(v_foreign_ids, 1), 0) = 0 then
        return query
        with dates as (
            select distinct d as as_of from unnest(p_days) d
        ),
        base_cu as (
            select i.id, i.currency
            from instrument i
            where i.kind = 'cash'
              and i.currency = v_base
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
        select d.as_of, cu.currency, cu.id, 1::numeric
        from dates d
        cross join base_cu cu;
        return;
    end if;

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
        return;
    end if;

    select array(
        select distinct (x::timestamp at time zone 'UTC')
        from unnest(p_days) d,
             lateral (
                 values (d),
                        (case extract(isodow from d)
                             when 6 then d - 1
                             when 7 then d - 2
                             else d
                         end)
             ) v(x)
    ) into v_probe_ts;

    select exists(
        select 1
        from price p
        where p.instrument_id = any(v_foreign_ids)
          and p.ts = any(v_probe_ts)
          and extract(isodow from (p.ts at time zone 'UTC')) >= 6
    ) into v_has_weekend;

    if not v_has_weekend then
        return query
        with dates as materialized (
            select distinct d as as_of,
                   ((case extract(isodow from d)
                         when 6 then d - 1
                         when 7 then d - 2
                         else d
                     end)::timestamp at time zone 'UTC') as ts_fri
            from unnest(p_days) d
        ),
        foreign_cu as materialized (
            select i.id, i.currency from instrument i where i.id = any(v_foreign_ids)
        ),
        fetched as materialized (
            select p.instrument_id, p.ts, p.unit_price
            from price p
            where p.instrument_id = any(v_foreign_ids)
              and p.ts = any(v_probe_ts)
        ),
        base_cu as (
            select i.id, i.currency
            from instrument i
            where i.kind = 'cash'
              and i.currency = v_base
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
               coalesce(f.unit_price, fb.unit_price)
        from foreign_cu cu
        cross join dates d
        left join fetched f on f.instrument_id = cu.id and f.ts = d.ts_fri
        left join lateral (
            select p.unit_price
            from price p
            where f.instrument_id is null
              and p.instrument_id = cu.id
              and p.ts < ((d.as_of + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) fb on true
        union all
        select d.as_of, cu.currency, cu.id, 1::numeric
        from dates d
        cross join base_cu cu;
        return;
    end if;

    return query
    with dates as materialized (
        select distinct d as as_of,
               (d::timestamp at time zone 'UTC') as ts_exact,
               ((case extract(isodow from d)
                     when 6 then d - 1
                     when 7 then d - 2
                     else d
                 end)::timestamp at time zone 'UTC') as ts_fri
        from unnest(p_days) d
    ),
    foreign_cu as materialized (
        select i.id, i.currency from instrument i where i.id = any(v_foreign_ids)
    ),
    fetched as materialized (
        select p.instrument_id, p.ts, p.unit_price
        from price p
        where p.instrument_id = any(v_foreign_ids)
          and p.ts = any(v_probe_ts)
    ),
    base_cu as (
        select i.id, i.currency
        from instrument i
        where i.kind = 'cash'
          and i.currency = v_base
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
           coalesce(f1.unit_price, f2.unit_price, fb.unit_price)
    from foreign_cu cu
    cross join dates d
    left join fetched f1 on f1.instrument_id = cu.id and f1.ts = d.ts_exact
    left join fetched f2 on f2.instrument_id = cu.id and f2.ts = d.ts_fri
    left join lateral (
        select p.unit_price
        from price p
        where f1.instrument_id is null
          and f2.instrument_id is null
          and p.instrument_id = cu.id
          and p.ts < ((d.as_of + 1)::timestamp at time zone 'UTC')
        order by p.ts desc
        limit 1
    ) fb on true
    union all
    select d.as_of, cu.currency, cu.id, 1::numeric
    from dates d
    cross join base_cu cu;
end
$$;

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
    v_held_ids uuid[];
    v_probe_ts timestamptz[];
begin
    if v_n = 0 then
        return;
    end if;

    if v_n = 1 then
        return query select * from valuation_grid_day(p_user, p_days[1]);
        return;
    end if;

    select array(
        select distinct i.id
        from instrument i
        join holding h    on h.instrument_id = i.id
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        where c.user_id = p_user and i.kind <> 'cash'
    ) into v_held_ids;

    if v_n <= 4 then
        return query
        with held as materialized (
            select i.id, i.kind, i.currency
            from instrument i
            where i.id = any(v_held_ids)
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
        return;
    end if;

    select array(
        select distinct (x::timestamp at time zone 'UTC')
        from unnest(p_days) d,
             lateral (
                 values (d),
                        (case extract(isodow from d)
                             when 6 then d - 1
                             when 7 then d - 2
                             else d
                         end)
             ) v(x)
    ) into v_probe_ts;

    return query
    with dates as materialized (
        select distinct d as as_of,
               (d::timestamp at time zone 'UTC') as ts_exact,
               ((case extract(isodow from d)
                     when 6 then d - 1
                     when 7 then d - 2
                     else d
                 end)::timestamp at time zone 'UTC') as ts_fri
        from unnest(p_days) d
    ),
    held as materialized (
        select i.id, i.kind, i.currency
        from instrument i
        where i.id = any(v_held_ids)
    ),
    fetched as materialized (
        select p.instrument_id, p.ts, p.unit_price, p.currency as price_currency
        from price p
        where p.instrument_id = any(v_held_ids)
          and p.ts = any(v_probe_ts)
    ),
    lp as materialized (
        select d.as_of, i.id, i.kind, i.currency,
               coalesce(f1.unit_price, f2.unit_price, fb.unit_price) as unit_price,
               coalesce(f1.price_currency, f2.price_currency, fb.currency) as price_currency
        from held i
        cross join dates d
        left join fetched f1 on f1.instrument_id = i.id and f1.ts = d.ts_exact
        left join fetched f2 on f2.instrument_id = i.id and f2.ts = d.ts_fri
        left join lateral (
            select p.unit_price, p.currency
            from price p
            where f1.instrument_id is null
              and f2.instrument_id is null
              and p.instrument_id = i.id
              and p.ts < ((d.as_of + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) fb on true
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
end
$$;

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
    v_days date[];
    v_nd int;
    v_min date;
    v_max date;
    v_span int;
    v_lb int[];
begin
    if v_n = 0 or coalesce(array_length(p_holding_ids, 1), 0) = 0 then
        return;
    end if;

    if v_n = 1 then
        return query select * from lot_basis_day(p_holding_ids, p_days[1]);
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
        lot_agg as materialized (
            select l.holding_id,
                   sum(l.quantity * l.unit_price + l.fee) filter (where l.side = 'buy')
                     / nullif(sum(l.quantity) filter (where l.side = 'buy'), 0) as mean_price,
                   coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end), 0) as explained_now
            from lot l
            where l.holding_id = any(p_holding_ids)
            group by l.holding_id
        ),
        anchor as materialized (
            select ids.holding_id,
                   h.quantity as held,
                   h.cost_basis as provider_basis,
                   i.kind = 'cash' as is_cash,
                   la.mean_price,
                   coalesce(la.explained_now, 0) as explained_now
            from ids
            join holding h    on h.id = ids.holding_id
            join instrument i on i.id = h.instrument_id
            left join lot_agg la on la.holding_id = ids.holding_id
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
                   coalesce(sum(l.quantity * (l.unit_price - a.mean_price) - l.fee)
                            filter (where l.side = 'sell' and l.acquired_on <= d.as_of), 0) as realised
            from lot l
            join anchor a on a.holding_id = l.holding_id
            cross join days d
            group by l.holding_id, d.as_of
        )
        select a.holding_id,
               d.as_of,
               a.mean_price,
               coalesce(p.explained_qty, 0),
               case
                   when a.is_cash then coalesce(cd.quantity, a.provider_basis)
                   when a.mean_price is null then a.provider_basis
                   when a.explained_now = a.held then a.mean_price * coalesce(p.explained_qty, 0)
                   else a.mean_price * coalesce(p.explained_qty, 0)
                        + (a.provider_basis - a.mean_price * a.explained_now)
               end,
               coalesce(p.realised, 0)
        from anchor a
        cross join days d
        left join per_day p on p.holding_id = a.holding_id and p.as_of = d.as_of
        left join cash_day cd on cd.holding_id = a.holding_id and cd.as_of = d.as_of;
        return;
    end if;

    select array_agg(distinct d order by d) into v_days from unnest(p_days) d;
    v_nd := coalesce(array_length(v_days, 1), 0);
    v_min := v_days[1];
    v_max := v_days[v_nd];
    v_span := (v_max - v_min) + 1;

    if coalesce(array_length(v_cash_ids, 1), 0) = 0 and v_span <= 20000 then
        v_lb := day_lower_bound_table(v_days);

        return query
        with ids as (
            select distinct u as holding_id from unnest(p_holding_ids) u
        ),
        la as (
            select l.holding_id,
                   sum(l.quantity * l.unit_price + l.fee) filter (where l.side = 'buy')
                     / nullif(sum(l.quantity) filter (where l.side = 'buy'), 0) as mp,
                   coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end), 0) as eq_now
            from lot l
            where l.holding_id = any(p_holding_ids)
            group by l.holding_id
        ),
        anchor as materialized (
            select ids.holding_id,
                   h.quantity as held,
                   h.cost_basis as pbasis,
                   la.mp,
                   coalesce(la.eq_now, 0) as eq_now,
                   case when la.mp is not null and coalesce(la.eq_now, 0) <> h.quantity
                        then h.cost_basis - la.mp * coalesce(la.eq_now, 0)
                        else 0 end as extra
            from ids
            join holding h on h.id = ids.holding_id
            left join la on la.holding_id = ids.holding_id
        ),
        lot_days as (
            select l.holding_id,
                   l.acquired_on as day,
                   sum(case when l.side = 'buy' then l.quantity else -l.quantity end) as qd,
                   coalesce(sum(l.quantity * (l.unit_price - a.mp) - l.fee)
                            filter (where l.side = 'sell'), 0) as rd
            from lot l
            join anchor a on a.holding_id = l.holding_id
            group by l.holding_id, l.acquired_on
        ),
        cum as materialized (
            select ld.holding_id, ld.day,
                   sum(ld.qd) over (partition by ld.holding_id order by ld.day) as eq,
                   sum(ld.rd) over (partition by ld.holding_id order by ld.day) as rl,
                   lead(ld.day) over (partition by ld.holding_id order by ld.day) as next_day
            from lot_days ld
        ),
        ivs as (
            select a.holding_id, a.mp, 0::numeric as eq,
                   case when a.mp is null then a.pbasis else a.extra end as bas,
                   0::numeric as rl,
                   1 as lo,
                   case
                       when min(c.day) is null or min(c.day) > v_max then v_nd
                       when min(c.day) <= v_min then 0
                       else v_lb[(min(c.day) - v_min) + 1] - 1
                   end as hi
            from anchor a
            left join cum c on c.holding_id = a.holding_id
            group by a.holding_id, a.mp, a.pbasis, a.extra
            union all
            select c.holding_id, a.mp, c.eq,
                   case when a.mp is null then a.pbasis else a.mp * c.eq + a.extra end as bas,
                   c.rl,
                   case
                       when c.day <= v_min then 1
                       when c.day > v_max then v_nd + 1
                       else v_lb[(c.day - v_min) + 1]
                   end as lo,
                   case
                       when c.next_day is null or c.next_day > v_max then v_nd
                       when c.next_day <= v_min then 0
                       else v_lb[(c.next_day - v_min) + 1] - 1
                   end as hi
            from cum c
            join anchor a on a.holding_id = c.holding_id
        )
        select iv.holding_id, v_days[g] as as_of, iv.mp, iv.eq, iv.bas, iv.rl
        from ivs iv
        cross join lateral generate_series(iv.lo, iv.hi) g
        where iv.lo <= iv.hi;
        return;
    end if;

    return query
    with ids as materialized (
        select distinct u as holding_id from unnest(p_holding_ids) u
    ),
    days as materialized (
        select d as as_of from unnest(v_days) d
    ),
    la as materialized (
        select l.holding_id,
               sum(l.quantity * l.unit_price + l.fee) filter (where l.side = 'buy')
                 / nullif(sum(l.quantity) filter (where l.side = 'buy'), 0) as mean_price,
               coalesce(sum(case when l.side = 'buy' then l.quantity else -l.quantity end), 0) as explained_now
        from lot l
        where l.holding_id = any(p_holding_ids)
        group by l.holding_id
    ),
    anchor as materialized (
        select ids.holding_id,
               h.quantity as held,
               h.cost_basis as provider_basis,
               i.kind = 'cash' as is_cash,
               la.mean_price,
               coalesce(la.explained_now, 0) as explained_now
        from ids
        join holding h    on h.id = ids.holding_id
        join instrument i on i.id = h.instrument_id
        left join la on la.holding_id = ids.holding_id
    ),
    cash_exact as materialized (
        select hs.holding_id, hs.as_of, hs.quantity
        from holding_snapshot hs
        where hs.holding_id = any(v_cash_ids)
          and hs.as_of >= v_min and hs.as_of <= v_max
          and hs.as_of = any(v_days)
        union all
        select hb.holding_id, hb.as_of, hb.quantity
        from holding_backfill hb
        where hb.holding_id = any(v_cash_ids)
          and hb.as_of >= v_min and hb.as_of <= v_max
          and hb.as_of = any(v_days)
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
               sum(l.quantity * (l.unit_price - a.mean_price) - l.fee)
                   filter (where l.side = 'sell') as realised_delta
        from lot l
        join anchor a on a.holding_id = l.holding_id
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
           a.mean_price,
           coalesce(iv.explained_qty, 0),
           case
               when a.is_cash then coalesce(cd.quantity, a.provider_basis)
               when a.mean_price is null then a.provider_basis
               when a.explained_now = a.held then a.mean_price * coalesce(iv.explained_qty, 0)
               else a.mean_price * coalesce(iv.explained_qty, 0)
                    + (a.provider_basis - a.mean_price * a.explained_now)
           end,
           coalesce(iv.realised, 0)
    from anchor a
    cross join days d
    left join intervals iv
      on iv.holding_id = a.holding_id
     and d.as_of >= iv.from_day
     and (iv.to_day is null or d.as_of < iv.to_day)
    left join cash_day cd on cd.holding_id = a.holding_id and cd.as_of = d.as_of;
end
$$;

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
    v_sec_inst_ids uuid[];
    v_days date[];
    v_nd int;
    v_min date;
    v_max date;
    v_probe_ts timestamptz[];
    v_has_weekend boolean;
begin
    if v_n = 0 then
        return;
    end if;

    if v_n = 1 then
        return query select * from holding_day_values_day(p_user, p_days[1]);
        return;
    end if;

    select u.currency into v_rep_currency from users u where u.id = p_user;

    select array_agg(h.id),
           coalesce(array_agg(h.id) filter (where i.kind <> 'cash'), '{}'::uuid[]),
           coalesce(array_agg(distinct i.id) filter (where i.kind <> 'cash'), '{}'::uuid[])
      into v_all_holding_ids, v_sec_holding_ids, v_sec_inst_ids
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
        return;
    end if;

    select array_agg(distinct d order by d) into v_days from unnest(p_days) d;
    v_nd := coalesce(array_length(v_days, 1), 0);
    v_min := v_days[1];
    v_max := v_days[v_nd];

    select array(
        select distinct (x::timestamp at time zone 'UTC')
        from unnest(v_days) d,
             lateral (
                 values (d),
                        (case extract(isodow from d)
                             when 6 then d - 1
                             when 7 then d - 2
                             else d
                         end)
             ) v(x)
    ) into v_probe_ts;

    select exists(
        select 1
        from price p
        where p.instrument_id = any(v_sec_inst_ids)
          and p.ts = any(v_probe_ts)
          and extract(isodow from (p.ts at time zone 'UTC')) >= 6
    ) into v_has_weekend;

    return query
    with user_holdings as materialized (
        select h.id as holding_id, h.account_id, h.instrument_id,
               a.currency as account_currency, i.kind = 'cash' as is_cash,
               i.currency as inst_currency
        from holding h
        join account a    on a.id = h.account_id
        join instrument i on i.id = h.instrument_id
        where h.id = any(v_all_holding_ids)
    ),
    day_probes as materialized (
        select d as as_of,
               (d::timestamp at time zone 'UTC') as ts_exact,
               ((case extract(isodow from d)
                     when 6 then d - 1
                     when 7 then d - 2
                     else d
                 end)::timestamp at time zone 'UTC') as ts_fri
        from unnest(v_days) d
    ),
    sec_fetched as materialized (
        select p.instrument_id, p.ts, p.unit_price, p.currency as price_currency
        from price p
        where p.instrument_id = any(v_sec_inst_ids)
          and p.ts = any(v_probe_ts)
    ),
    sec_px as materialized (
        select d.as_of, i.instrument_id,
               coalesce(f1.unit_price, f2.unit_price, fb.unit_price) as unit_price,
               coalesce(f1.price_currency, f2.price_currency, fb.currency) as price_currency
        from unnest(v_sec_inst_ids) i(instrument_id)
        cross join day_probes d
        left join sec_fetched f1
          on v_has_weekend and f1.instrument_id = i.instrument_id and f1.ts = d.ts_exact
        left join sec_fetched f2
          on f2.instrument_id = i.instrument_id and f2.ts = d.ts_fri
        left join lateral (
            select p.unit_price, p.currency
            from price p
            where f1.instrument_id is null
              and f2.instrument_id is null
              and p.instrument_id = i.instrument_id
              and p.ts < ((d.as_of + 1)::timestamp at time zone 'UTC')
            order by p.ts desc
            limit 1
        ) fb on true
    ),
    needed_currencies as (
        select array(
            select distinct cur from (
                select v_rep_currency as cur
                union all
                select uh.account_currency from user_holdings uh
                union all
                select uh.inst_currency from user_holdings uh where uh.is_cash
                union all
                select sp.price_currency from sec_px sp where sp.price_currency is not null
            ) cur_all
            where cur is not null
        ) as arr
    ),
    fx as materialized (
        select f.as_of, f.currency, f.rate
        from fx_grid(v_days, (select arr from needed_currencies)) f
    ),
    sec_val as materialized (
        select sp.as_of, sp.instrument_id, sp.unit_price * qfx.rate as unit_value
        from sec_px sp
        left join fx qfx on qfx.as_of = sp.as_of and qfx.currency = sp.price_currency
    ),
    dates as materialized (
        select d.as_of, r.rate as reporting_rate
        from day_probes d
        left join fx r on r.as_of = d.as_of and r.currency = v_rep_currency
    ),
    exact_pts as materialized (
        select hs.holding_id, hs.as_of, hs.quantity, hs.value
        from holding_snapshot hs
        where hs.holding_id = any(v_all_holding_ids)
          and hs.as_of >= v_min and hs.as_of <= v_max
          and hs.as_of = any(v_days)
        union all
        select hb.holding_id, hb.as_of, hb.quantity, hb.value
        from holding_backfill hb
        where hb.holding_id = any(v_all_holding_ids)
          and hb.as_of >= v_min and hb.as_of <= v_max
          and hb.as_of = any(v_days)
    ),
    exact_check as materialized (
        select count(*) < (array_length(v_all_holding_ids, 1) * v_nd) as has_misses
        from exact_pts
    ),
    misses as (
        select uh.holding_id, d.as_of
        from user_holdings uh
        cross join dates d
        where (select has_misses from exact_check)
          and not exists (
              select 1 from exact_pts ep
              where ep.holding_id = uh.holding_id and ep.as_of = d.as_of
          )
    ),
    snaps as materialized (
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
    lb as materialized (
        select l.holding_id, l.as_of, l.basis
        from lot_basis(v_sec_holding_ids, v_days) l
    )
    select uh.holding_id, uh.account_id, d.as_of, v.value, v.invested,
           afx.rate, d.reporting_rate, v.fx_missing
    from snaps snap
    join user_holdings uh on uh.holding_id = snap.holding_id and uh.is_cash
    join dates d          on d.as_of = snap.as_of
    join fx cfx           on cfx.as_of = d.as_of and cfx.currency = uh.inst_currency
    left join fx afx      on afx.as_of = d.as_of and afx.currency = uh.account_currency
    cross join lateral holding_valuation(
        snap.quantity, cfx.rate, snap.value, snap.quantity, afx.rate, d.reporting_rate
    ) v
    union all
    select uh.holding_id, uh.account_id, d.as_of, v.value, v.invested,
           afx.rate, d.reporting_rate, v.fx_missing
    from snaps snap
    join user_holdings uh on uh.holding_id = snap.holding_id and not uh.is_cash
    join dates d          on d.as_of = snap.as_of
    join sec_val sv       on sv.instrument_id = uh.instrument_id and sv.as_of = d.as_of
    left join fx afx      on afx.as_of = d.as_of and afx.currency = uh.account_currency
    left join lb          on lb.holding_id = uh.holding_id and lb.as_of = d.as_of
    cross join lateral holding_valuation(
        snap.quantity, sv.unit_value, snap.value, lb.basis, afx.rate, d.reporting_rate
    ) v;
end
$$;

create or replace function account_values_today(p_user uuid)
returns table (account_id uuid, value_pivot numeric, value numeric, value_native numeric,
               fx_missing boolean)
language sql
stable
as $$
    select v.account_id,
           sum(v.value),
           fx_convert(sum(v.value), 1, v.reporting_rate),
           fx_convert(sum(v.value), 1, v.account_rate),
           bool_or(v.fx_missing)
    from holding_day_values_day(p_user, user_today(p_user)) v
    group by v.account_id, v.account_rate, v.reporting_rate
$$;

create or replace function budget_transaction_matches(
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
declare
    v_fetch bigint;
    v_want_cash boolean := p_bucket <> 'lots';
    v_want_lots boolean := (p_bucket in ('all', 'lots'))
        and cardinality(p_categories) = 0
        and not p_uncategorized
        and not p_needs_review
        and cardinality(p_tags) = 0;
begin
    if p_limit is not null then
        v_fetch := p_limit + coalesce(p_offset, 0);

        if v_want_cash and not v_want_lots then
            return query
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
                   null::text, null::text, null::text, null::text
            from transaction t
            join account a    on a.id = t.account_id
            join connection c on c.id = a.connection_id
            left join budget_category bc on bc.id = t.budget_category_id
            where c.user_id = p_user
              and not budget_investment_leg(t.type)
              and (p_search is null or t.description ilike '%' || p_search || '%')
              and (p_account is null or a.id = p_account)
              and (p_from is null or t.spent_on >= p_from)
              and (p_to is null or t.spent_on <= p_to)
              and (p_bucket = 'all'
                   or (p_bucket = 'in'  and t.amount > 0)
                   or (p_bucket = 'out' and t.amount < 0))
              and (cardinality(p_categories) = 0 or t.budget_category_id = any(p_categories))
              and (not p_uncategorized or t.budget_category_id is null)
              and (not p_needs_review or coalesce(budget_needs_review(
                      t.category_source, t.category_reviewed_at,
                      t.category_confidence, bc.kind, p_threshold), false))
              and (cardinality(p_tags) = 0
                   or (select count(distinct tt.tag_id)
                         from budget_transaction_tag tt
                        where tt.transaction_id = t.id
                          and tt.tag_id = any(p_tags)) = cardinality(p_tags))
              and (p_include_transfers or not coalesce(bc.system_key = 'internal_transfer', false))
            order by t.spent_on desc, t.id
            limit p_limit offset p_offset;
            return;
        end if;

        if v_want_lots and not v_want_cash then
            return query
            select l.id, l.acquired_on, l.side, null::text,
                   lot_cash_amount(l.side, l.quantity, l.unit_price, l.fee),
                   'lot'::text,
                   coalesce(i.symbol, i.meta->>'yahoo_symbol', i.isin, i.name),
                   l.quantity, l.unit_price, l.fee,
                   a.id, a.name, a.color, a.currency,
                   null::uuid, null::text, null::text, null::text, null::text, null::text,
                   null::text, null::numeric, false, false, false, false, false,
                   i.kind, i.isin, i.symbol, i.name
            from lot l
            join holding h    on h.id = l.holding_id
            join instrument i on i.id = h.instrument_id
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = p_user
              and (p_search is null
                   or coalesce(i.symbol, i.meta->>'yahoo_symbol', i.isin, i.name) ilike '%' || p_search || '%')
              and (p_account is null or a.id = p_account)
              and (p_from is null or l.acquired_on >= p_from)
              and (p_to is null or l.acquired_on <= p_to)
            order by l.acquired_on desc, l.id
            limit p_limit offset p_offset;
            return;
        end if;

        return query
        select * from (
            (select t.id, t.spent_on as day, t.type as kind, t.description, t.amount,
                    'cash'::text as source, null::text as ticker,
                    null::numeric as quantity, null::numeric as unit_price, null::numeric as fee,
                    a.id as account_id, a.name as account_name, a.color as account_color,
                    a.currency as account_currency,
                    t.budget_category_id as category_id, bc.name as category_name,
                    bc.default_key as category_default_key, bc.color as category_color,
                    bc.icon as category_icon, bc.kind as category_kind,
                    t.category_source, t.category_confidence,
                    coalesce(budget_needs_review(t.category_source, t.category_reviewed_at,
                                                 t.category_confidence, bc.kind, p_threshold), false) as needs_review,
                    (t.checked_at is not null) as checked,
                    (t.transfer_pair_id is not null) as is_transfer,
                    budget_orphan_transfer(t.category_source, t.transfer_pair_id) as is_orphan_transfer,
                    coalesce(bc.system_key = 'internal_transfer', false) as is_internal_transfer,
                    null::text as instrument_kind, null::text as instrument_isin,
                    null::text as instrument_symbol, null::text as instrument_name
             from transaction t
             join account a    on a.id = t.account_id
             join connection c on c.id = a.connection_id
             left join budget_category bc on bc.id = t.budget_category_id
             where c.user_id = p_user
               and not budget_investment_leg(t.type)
               and (p_search is null or t.description ilike '%' || p_search || '%')
               and (p_account is null or a.id = p_account)
               and (p_from is null or t.spent_on >= p_from)
               and (p_to is null or t.spent_on <= p_to)
               and (p_include_transfers or not coalesce(bc.system_key = 'internal_transfer', false))
             order by t.spent_on desc, t.id
             limit v_fetch)
            union all
            (select l.id, l.acquired_on as day, l.side as kind, null::text as description,
                    lot_cash_amount(l.side, l.quantity, l.unit_price, l.fee) as amount,
                    'lot'::text as source,
                    coalesce(i.symbol, i.meta->>'yahoo_symbol', i.isin, i.name) as ticker,
                    l.quantity, l.unit_price, l.fee,
                    a.id as account_id, a.name as account_name, a.color as account_color,
                    a.currency as account_currency,
                    null::uuid, null::text, null::text, null::text, null::text, null::text,
                    null::text, null::numeric, false, false, false, false, false,
                    i.kind, i.isin, i.symbol, i.name
             from lot l
             join holding h    on h.id = l.holding_id
             join instrument i on i.id = h.instrument_id
             join account a    on a.id = h.account_id
             join connection c on c.id = a.connection_id
             where c.user_id = p_user
               and (p_search is null
                    or coalesce(i.symbol, i.meta->>'yahoo_symbol', i.isin, i.name) ilike '%' || p_search || '%')
               and (p_account is null or a.id = p_account)
               and (p_from is null or l.acquired_on >= p_from)
               and (p_to is null or l.acquired_on <= p_to)
             order by l.acquired_on desc, l.id
             limit v_fetch)
        ) u
        order by u.day desc, u.id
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
