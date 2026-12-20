use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::budget::vocab::{CategoryKind, CategorySource, RowSource};
use crate::error::CoreError;
use crate::pg_decimal::{PgDateVec, PgDecimal, PgDecimalVec};
use crate::valuation;

macro_rules! with_filter_args {
    ($macro:ident!($($head:tt)*), $user_id:expr, $f:expr $(, $extra:expr)* $(,)?) => {
        sqlx::$macro!(
            $($head)*,
            $user_id,
            $f.review_threshold,
            $f.search,
            $f.account_id,
            $f.from,
            $f.to,
            $f.bucket.as_str(),
            &$f.category_ids,
            &$f.tag_ids,
            $f.uncategorized,
            $f.needs_review,
            $f.include_transfers
            $(, $extra)*
        )
    };
}

pub struct TransactionListRow {
    pub id: Uuid,
    pub day: NaiveDate,
    pub kind: String,
    pub description: Option<String>,
    pub amount: Decimal,
    pub amount_reporting: Option<Decimal>,
    pub source: RowSource,
    pub ticker: Option<String>,
    pub instrument_kind: Option<String>,
    pub instrument_isin: Option<String>,
    pub instrument_symbol: Option<String>,
    pub instrument_name: Option<String>,
    pub quantity: Option<Decimal>,
    pub unit_price: Option<Decimal>,
    pub fee: Option<Decimal>,
    pub account_id: Uuid,
    pub account_name: String,
    pub account_color: String,
    pub account_currency: String,

    pub category_id: Option<Uuid>,
    pub category_name: Option<String>,
    pub category_default_key: Option<String>,
    pub category_color: Option<String>,
    pub category_icon: Option<String>,
    pub category_kind: Option<CategoryKind>,
    pub category_source: Option<CategorySource>,
    pub category_confidence: Option<Decimal>,
    pub needs_review: bool,
    pub checked: bool,
    pub is_transfer: bool,
    pub is_orphan_transfer: bool,
}

crate::text_enum::text_enum! {
    #[derive(Default)]
    pub enum TypeBucket {
        #[default]
        All = "all",
        MoneyIn = "in",
        MoneyOut = "out",
        Lots = "lots",
    }
}

#[derive(Debug, Clone)]
pub struct TransactionFilters {
    pub search: Option<String>,
    pub account_id: Option<Uuid>,
    pub bucket: TypeBucket,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub category_ids: Vec<Uuid>,
    pub tag_ids: Vec<Uuid>,
    pub uncategorized: bool,
    pub needs_review: bool,
    pub include_transfers: bool,
    pub review_threshold: Decimal,
    pub limit: i64,
    pub offset: i64,
}

impl Default for TransactionFilters {
    fn default() -> Self {
        Self {
            search: None,
            account_id: None,
            bucket: TypeBucket::All,
            from: None,
            to: None,
            category_ids: vec![],
            tag_ids: vec![],
            uncategorized: false,
            needs_review: false,
            include_transfers: true,
            review_threshold: crate::repo::prefs::threshold_fraction(
                crate::repo::prefs::DEFAULT_BUDGET_AI_THRESHOLD,
            ),
            limit: 200,
            offset: 0,
        }
    }
}

pub async fn transactions(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    f: &TransactionFilters,
) -> Result<Vec<TransactionListRow>, CoreError> {
    let bounded = f.from.is_some();
    let fx_pref_fut = async {
        if bounded {
            valuation::load_fx_table(pool, user_id, f.from, f.to).await
        } else {
            Ok(None)
        }
    };

    let rows_fut = with_filter_args!(
        query!(
            r#"
            select id as "id!", day as "day!", kind as "kind!", description,
                   amount as "amount!: PgDecimal",
                   source as "source!: RowSource", ticker, instrument_kind, instrument_isin,
                   instrument_symbol, instrument_name,
                   quantity as "quantity?: PgDecimal",
                   unit_price as "unit_price?: PgDecimal",
                   fee as "fee?: PgDecimal",
                   account_id as "account_id!", account_name as "account_name!",
                   account_color as "account_color!", account_currency as "account_currency!",
                   category_id, category_name, category_default_key, category_color,
                   category_icon, category_kind as "category_kind: CategoryKind",
                   category_source as "category_source: CategorySource",
                   category_confidence as "category_confidence?: PgDecimal",
                   needs_review as "needs_review!", checked as "checked!",
                   is_transfer as "is_transfer!",
                   is_orphan_transfer as "is_orphan_transfer!"
            from budget_transaction_matches(
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14
            )
            order by day desc, id
            "#
        ),
        user_id,
        f,
        f.limit,
        f.offset,
    )
    .fetch_all(pool);

    let (fx_pref, raw_rows) = tokio::try_join!(fx_pref_fut, async {
        rows_fut.await.map_err(CoreError::from)
    },)?;

    if raw_rows.is_empty() {
        return Ok(Vec::new());
    }

    let fx_opt = if bounded {
        fx_pref
    } else {
        let max_day = raw_rows[0].day;
        let min_day = raw_rows[raw_rows.len() - 1].day;
        valuation::load_fx_table(pool, user_id, Some(min_day), Some(max_day)).await?
    };

    let mut out = Vec::with_capacity(raw_rows.len());
    for r in raw_rows {
        let amt = r.amount.0;
        let amount_reporting = fx_opt
            .as_ref()
            .and_then(|fx| fx.convert_to_reporting(amt, &r.account_currency, r.day));
        out.push(TransactionListRow {
            id: r.id,
            day: r.day,
            kind: r.kind,
            description: r.description,
            amount: amt,
            amount_reporting,
            source: r.source,
            ticker: r.ticker,
            instrument_kind: r.instrument_kind,
            instrument_isin: r.instrument_isin,
            instrument_symbol: r.instrument_symbol,
            instrument_name: r.instrument_name,
            quantity: r.quantity.map(|v| v.0),
            unit_price: r.unit_price.map(|v| v.0),
            fee: r.fee.map(|v| v.0),
            account_id: r.account_id,
            account_name: r.account_name,
            account_color: r.account_color,
            account_currency: r.account_currency,
            category_id: r.category_id,
            category_name: r.category_name,
            category_default_key: r.category_default_key,
            category_color: r.category_color,
            category_icon: r.category_icon,
            category_kind: r.category_kind,
            category_source: r.category_source,
            category_confidence: r.category_confidence.map(|v| v.0),
            needs_review: r.needs_review,
            checked: r.checked,
            is_transfer: r.is_transfer,
            is_orphan_transfer: r.is_orphan_transfer,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct TagRef {
    pub id: Uuid,
    pub name: String,
    pub color: Option<String>,
}

pub async fn tags_for_transactions(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, Vec<TagRef>>, CoreError> {
    let rows = sqlx::query!(
        r#"
        select tt.transaction_id as "transaction_id!",
               g.id   as "id!",
               g.name as "name!",
               g.color
        from budget_transaction_tag tt
        join budget_tag g on g.id = tt.tag_id
        where tt.transaction_id = any($1)
          and g.user_id = $2
        order by g.created_at, g.name, g.id
        "#,
        ids,
        user_id,
    )
    .fetch_all(pool)
    .await?;

    let mut map: std::collections::HashMap<Uuid, Vec<TagRef>> = std::collections::HashMap::new();
    for r in rows {
        map.entry(r.transaction_id).or_default().push(TagRef {
            id: r.id,
            name: r.name,
            color: r.color,
        });
    }
    Ok(map)
}

#[derive(Debug, Clone, Copy)]
pub struct TransactionCounts {
    pub matching: i64,
    pub total: i64,
    pub uncategorized: i64,
    pub selectable: i64,
    pub matching_total: Decimal,
    pub fx_missing: bool,
}

struct CashCountGroup {
    needs_fx: bool,
    account_currency: String,
    row_count: i64,
    base_sum: PgDecimal,
    days: Option<PgDateVec>,
    day_sums: Option<PgDecimalVec>,
}

pub async fn transaction_counts(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    f: &TransactionFilters,
) -> Result<TransactionCounts, CoreError> {
    let want_cash = f.bucket != TypeBucket::Lots;
    let want_lots = matches!(f.bucket, TypeBucket::All | TypeBucket::Lots)
        && f.category_ids.is_empty()
        && !f.uncategorized
        && !f.needs_review
        && f.tag_ids.is_empty();

    let tagged_ids: Option<Vec<Uuid>> = if !f.tag_ids.is_empty() && want_cash {
        let n_tags = f.tag_ids.len() as i64;
        let ids = sqlx::query_scalar!(
            r#"
            select tt.transaction_id as "id!"
            from budget_transaction_tag tt
            where tt.tag_id = any($1)
            group by tt.transaction_id
            having count(distinct tt.tag_id) = $2
            "#,
            &f.tag_ids,
            n_tags,
        )
        .fetch_all(pool)
        .await?;
        Some(ids)
    } else {
        None
    };

    let prefetch_fx = f.tag_ids.is_empty() && f.category_ids.is_empty() && f.search.is_none();
    let fx_fut = async {
        if prefetch_fx {
            valuation::load_fx_table(pool, user_id, f.from, f.to).await
        } else {
            Ok(None)
        }
    };

    let totals_all_fut = sqlx::query!(
        r#"
        with cash_all as (
            select count(*) as n,
                   count(*) filter (where t.budget_category_id is null) as uncategorized
            from transaction t
            join account a    on a.id = t.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = $1
              and not budget_investment_leg(t.type)
        ),
        lot_all as (
            select count(*) as n
            from lot l
            join holding h    on h.id = l.holding_id
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = $1
        )
        select (ca.n + la.n) as "total!", ca.uncategorized as "uncategorized!"
        from cash_all ca, lot_all la
        "#,
        user_id,
    )
    .fetch_one(pool);

    let lot_matching_fut = async {
        if !want_lots {
            return Ok::<i64, CoreError>(0);
        }
        let n = sqlx::query_scalar!(
            r#"
            select count(*) as "n!"
            from lot l
            join holding h    on h.id = l.holding_id
            join instrument i on i.id = h.instrument_id
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = $1
              and ($2::text is null
                   or coalesce(i.symbol, i.meta->>'yahoo_symbol', i.isin, i.name) ilike '%' || $2 || '%')
              and ($3::uuid is null or a.id = $3)
              and ($4::date is null or l.acquired_on >= $4)
              and ($5::date is null or l.acquired_on <= $5)
            "#,
            user_id,
            f.search,
            f.account_id,
            f.from,
            f.to,
        )
        .fetch_one(pool)
        .await?;
        Ok(n)
    };

    let cash_groups_fut = async {
        if !want_cash {
            return Ok::<Vec<CashCountGroup>, CoreError>(Vec::new());
        }
        if let Some(ref ids) = tagged_ids {
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            let rows = sqlx::query_as!(
                CashCountGroup,
                r#"
                with meta as materialized (
                    select (select s.base_currency from app_settings s where s.id = 1) as base_currency,
                           u.currency as reporting_currency
                    from users u
                    where u.id = $1
                ),
                matched as (
                    select not coalesce(a.currency = m.reporting_currency and a.currency = m.base_currency, false) as needs_fx,
                           a.currency as account_currency,
                           t.spent_on as day,
                           t.amount
                    from transaction t
                    cross join meta m
                    join account a    on a.id = t.account_id
                    join connection c on c.id = a.connection_id
                    left join budget_category bc on bc.id = t.budget_category_id
                    where t.id = any($12)
                      and c.user_id = $1
                      and not budget_investment_leg(t.type)
                      and ($3::text is null or t.description ilike '%' || $3 || '%')
                      and ($4::uuid is null or a.id = $4)
                      and ($5::date is null or t.spent_on >= $5)
                      and ($6::date is null or t.spent_on <= $6)
                      and ($7::text = 'all'
                           or ($7 = 'in'  and t.amount > 0)
                           or ($7 = 'out' and t.amount < 0))
                      and (cardinality($8::uuid[]) = 0 or t.budget_category_id = any($8))
                      and (not $9::bool or t.budget_category_id is null)
                      and (not $10::bool or coalesce(budget_needs_review(
                              t.category_source, t.category_reviewed_at,
                              t.category_confidence, bc.kind, $2), false))
                      and ($11::bool or not coalesce(bc.system_key = 'internal_transfer', false))
                ),
                by_day as (
                    select needs_fx,
                           account_currency,
                           case when needs_fx then day else null::date end as day,
                           count(*) as cnt,
                           coalesce(sum(amount), 0) as amt
                    from matched
                    group by needs_fx, account_currency, case when needs_fx then day else null::date end
                )
                select needs_fx as "needs_fx!",
                       account_currency as "account_currency!",
                       sum(cnt)::bigint as "row_count!",
                       coalesce(sum(amt) filter (where not needs_fx), 0) as "base_sum!: PgDecimal",
                       array_agg(day) filter (where needs_fx) as "days?: PgDateVec",
                       array_agg(amt) filter (where needs_fx) as "day_sums?: PgDecimalVec"
                from by_day
                group by needs_fx, account_currency
                "#,
                user_id,
                f.review_threshold,
                f.search,
                f.account_id,
                f.from,
                f.to,
                f.bucket.as_str(),
                &f.category_ids,
                f.uncategorized,
                f.needs_review,
                f.include_transfers,
                ids,
            )
            .fetch_all(pool)
            .await?;
            return Ok(rows);
        }

        let rows = sqlx::query_as!(
            CashCountGroup,
            r#"
            with meta as materialized (
                select (select s.base_currency from app_settings s where s.id = 1) as base_currency,
                       u.currency as reporting_currency
                from users u
                where u.id = $1
            ),
            matched as (
                select not coalesce(a.currency = m.reporting_currency and a.currency = m.base_currency, false) as needs_fx,
                       a.currency as account_currency,
                       t.spent_on as day,
                       t.amount
                from transaction t
                cross join meta m
                join account a    on a.id = t.account_id
                join connection c on c.id = a.connection_id
                left join budget_category bc on bc.id = t.budget_category_id
                where c.user_id = $1
                  and not budget_investment_leg(t.type)
                  and ($3::text is null or t.description ilike '%' || $3 || '%')
                  and ($4::uuid is null or a.id = $4)
                  and ($5::date is null or t.spent_on >= $5)
                  and ($6::date is null or t.spent_on <= $6)
                  and ($7::text = 'all'
                       or ($7 = 'in'  and t.amount > 0)
                       or ($7 = 'out' and t.amount < 0))
                  and (cardinality($8::uuid[]) = 0 or t.budget_category_id = any($8))
                  and (not $9::bool or t.budget_category_id is null)
                  and (not $10::bool or coalesce(budget_needs_review(
                          t.category_source, t.category_reviewed_at,
                          t.category_confidence, bc.kind, $2), false))
                  and ($11::bool or not coalesce(bc.system_key = 'internal_transfer', false))
            ),
            by_day as (
                select needs_fx,
                       account_currency,
                       case when needs_fx then day else null::date end as day,
                       count(*) as cnt,
                       coalesce(sum(amount), 0) as amt
                from matched
                group by needs_fx, account_currency, case when needs_fx then day else null::date end
            )
            select needs_fx as "needs_fx!",
                   account_currency as "account_currency!",
                   sum(cnt)::bigint as "row_count!",
                   coalesce(sum(amt) filter (where not needs_fx), 0) as "base_sum!: PgDecimal",
                   array_agg(day) filter (where needs_fx) as "days?: PgDateVec",
                   array_agg(amt) filter (where needs_fx) as "day_sums?: PgDecimalVec"
            from by_day
            group by needs_fx, account_currency
            "#,
            user_id,
            f.review_threshold,
            f.search,
            f.account_id,
            f.from,
            f.to,
            f.bucket.as_str(),
            &f.category_ids,
            f.uncategorized,
            f.needs_review,
            f.include_transfers,
        )
        .fetch_all(pool)
        .await?;
        Ok(rows)
    };

    let (fx_pref, totals_all, lot_matching, cash_groups) = tokio::try_join!(
        fx_fut,
        async { totals_all_fut.await.map_err(CoreError::from) },
        lot_matching_fut,
        cash_groups_fut,
    )?;

    let mut selectable = 0i64;
    let mut matching_total = Decimal::ZERO;
    let mut fx_missing = false;

    let any_fx = cash_groups.iter().any(|g| g.needs_fx);
    let fx_opt = if !any_fx {
        None
    } else if prefetch_fx {
        fx_pref
    } else {
        let mut min_day: Option<NaiveDate> = None;
        let mut max_day: Option<NaiveDate> = None;
        for g in &cash_groups {
            if g.needs_fx
                && let Some(ref days) = g.days
            {
                for &d in &days.0 {
                    min_day = Some(min_day.map_or(d, |cur| cur.min(d)));
                    max_day = Some(max_day.map_or(d, |cur| cur.max(d)));
                }
            }
        }
        if min_day.is_some() {
            valuation::load_fx_table(pool, user_id, min_day, max_day).await?
        } else {
            None
        }
    };

    for g in &cash_groups {
        selectable += g.row_count;
        if !g.needs_fx {
            matching_total += g.base_sum.0;
            continue;
        }
        if let (Some(days), Some(sums)) = (&g.days, &g.day_sums) {
            for (&day, &sum_amt) in days.0.iter().zip(&sums.0) {
                match fx_opt
                    .as_ref()
                    .and_then(|fx| fx.convert_to_reporting(sum_amt, &g.account_currency, day))
                {
                    Some(v) => matching_total += v,
                    None => fx_missing = true,
                }
            }
        }
    }

    Ok(TransactionCounts {
        matching: selectable + lot_matching,
        total: totals_all.total,
        uncategorized: totals_all.uncategorized,
        selectable,
        matching_total,
        fx_missing,
    })
}

pub async fn matching_transaction_ids(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    f: &TransactionFilters,
) -> Result<Vec<Uuid>, CoreError> {
    let ids = with_filter_args!(
        query_scalar!(
            r#"
        select id as "id!"
        from budget_transaction_matches($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
        where source = 'cash'
        order by day desc, id
        "#
        ),
        user_id,
        f,
    )
    .fetch_all(pool)
    .await?;
    Ok(ids)
}
