//! The Transactions page: rows, header counts and "select all shown" ids, all through
//! `budget_transaction_matches`, so they cannot disagree about which rows a filter admits.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::budget::vocab::{CategoryKind, CategorySource, RowSource};
use crate::error::CoreError;

/// Passes `budget_transaction_matches`' twelve arguments as `$1`..`$12`, then `$extra` from `$13`.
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
    /// In `account_currency`, as the provider sent it; not converted.
    pub amount: Decimal,
    /// The same movement in the reader's currency at the transaction's date, so a multi-row selection can be
    /// totalled without a round trip. `None` when either currency has no rate that day.
    pub amount_reporting: Option<Decimal>,
    /// Structured so the frontend's i18n and number formatting render the lot fields.
    pub source: RowSource,
    pub ticker: Option<String>,
    /// Builds a lot row's logo (`Logos::instrument` in `providers`); null on a cash row.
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
    /// Also the currency of a lot row's `amount`: lot prices are in the account's currency, as `lot_basis` and
    /// the holdings table assume.
    pub account_currency: String,

    // All null/false on a lot row: a purchase is an investment record, not a budget item.
    pub category_id: Option<Uuid>,
    pub category_name: Option<String>,
    pub category_default_key: Option<String>,
    pub category_color: Option<String>,
    pub category_icon: Option<String>,
    pub category_kind: Option<CategoryKind>,
    pub category_source: Option<CategorySource>,
    pub category_confidence: Option<Decimal>,
    /// Derived: an unreviewed AI guess under the reader's threshold, with no category, or in a neutral category.
    pub needs_review: bool,
    pub checked: bool,
    pub is_transfer: bool,
    /// The pairing pass categorised this row but its link is gone (the user corrected the other half). Keyed on
    /// `category_source = 'pair'`, not the category: only pairing writes that source, always with a link. A
    /// cross-currency transfer categorised by hand never had a link and must not be flagged forever.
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
    /// Case-insensitive substring of `description` (cash rows) or `ticker`
    /// (lot rows).
    pub search: Option<String>,
    pub account_id: Option<Uuid>,
    pub bucket: TypeBucket,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// Several categories mean either of them.
    pub category_ids: Vec<Uuid>,
    /// Several tags mean all of them.
    pub tag_ids: Vec<Uuid>,
    pub uncategorized: bool,
    pub needs_review: bool,
    /// Internal transfers are hidden unless this is set.
    pub include_transfers: bool,
    /// Below this, an AI guess is in the review queue.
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

/// Every filter is optional inside `budget_transaction_matches`, so one prepared statement covers all
/// combinations and the macro still checks this query at compile time.
pub async fn transactions(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    f: &TransactionFilters,
) -> Result<Vec<TransactionListRow>, CoreError> {
    let rows = with_filter_args!(
        query_as!(
            TransactionListRow,
            r#"
        -- Filter, sort and page before converting, so the grid holds only this page's days and currencies.
        with filtered as materialized (
            select *
            from budget_transaction_matches(
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14
            )
        ),
        reporting as (
            select currency as code from users where id = $1
        ),
        grid as materialized (
            select as_of, currency, rate
            from fx_grid(
                array(select distinct day from filtered),
                array(
                    select distinct account_currency from filtered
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
        select id as "id!", day as "day!", kind as "kind!", description, amount as "amount!",
               fx_convert(filtered.amount, fx.account_rate, fx.reporting_rate) as "amount_reporting?",
               source as "source!: RowSource", ticker, instrument_kind, instrument_isin,
               instrument_symbol, instrument_name, quantity, unit_price, fee,
               account_id as "account_id!", account_name as "account_name!",
               account_color as "account_color!", account_currency as "account_currency!",
               filtered.category_id, category_name, category_default_key, category_color,
               category_icon, category_kind as "category_kind: CategoryKind",
               category_source as "category_source: CategorySource", category_confidence,
               needs_review as "needs_review!", checked as "checked!",
               is_transfer as "is_transfer!",
               is_orphan_transfer as "is_orphan_transfer!"
        from filtered
        left join rates fx on fx.as_of = filtered.day
                          and fx.currency = filtered.account_currency
        order by day desc, id
        "#
        ),
        user_id,
        f,
        f.limit,
        f.offset,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Debug, Clone)]
pub struct TagRef {
    pub id: Uuid,
    pub name: String,
    pub color: Option<String>,
}

/// Tags for a page of transactions in one round trip; untagged rows are absent from the map. Ordered like
/// `list_tags` (oldest first), not by name, so the row and the tag chooser read alike and assigning a tag
/// never makes one jump. The frontend drops the tail of an overflowing cell, so this order decides which
/// survive.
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
    /// Cash rows with no category, filters ignored.
    pub uncategorized: i64,
    /// The cash rows among `matching`: what "select all shown" selects. Lot rows carry no budget.
    pub selectable: i64,
    /// Summed in the reader's reporting currency, each at its own date.
    pub matching_total: Decimal,
    /// At least one selectable row had no rate on its day, so it is left out of `matching_total`.
    pub fx_missing: bool,
}

/// `matching` reads the same `budget_transaction_matches` as `transactions()`, so under `bucket: All` it
/// includes lot rows, unlike `matching_transaction_ids`, which keeps only cash ones (`selectable` and the
/// total follow that one).
pub async fn transaction_counts(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    f: &TransactionFilters,
) -> Result<TransactionCounts, CoreError> {
    let row = with_filter_args!(
        query!(
            r#"
        with matching as materialized (
            select source, amount, account_currency, day
            from budget_transaction_matches($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
        ),
        reporting as (
            select currency as code from users where id = $1
        ),
        -- Batch rates through `fx_grid` for only the currencies present, with the reporting rate on
        -- the same row so generic plans never rescan the grid per transaction.
        grid as materialized (
            select as_of, currency, rate
            from fx_grid(
                array(select distinct day from matching where source = 'cash'),
                array(
                    select distinct account_currency from matching where source = 'cash'
                    union
                    select code from reporting
                )
            )
        ),
        fx as materialized (
            select g.as_of as day, g.currency as account_currency,
                   g.rate as account_rate, r.rate as reporting_rate
            from grid g
            left join grid r
              on r.as_of = g.as_of
             and r.currency = (select code from reporting)
        ),
        converted as (
            select m.source, fx_convert(m.amount, fx.account_rate, fx.reporting_rate) as amount
            from matching m
            left join fx on m.source = 'cash' and fx.day = m.day and fx.account_currency = m.account_currency
        ),
        totals as (
            select count(*) as n,
                   count(*) filter (where source = 'cash') as selectable,
                   coalesce(sum(amount) filter (where source = 'cash'), 0) as total,
                   coalesce(bool_or(amount is null) filter (where source = 'cash'), false)
                       as fx_missing
            from converted
        ),
        cash_all as (
            select count(*) as n,
                   count(*) filter (where t.budget_category_id is null) as uncategorized
            from budget_transactions($1) t
        ),
        lot_all as (
            select count(*) as n
            from lot l
            join holding h    on h.id = l.holding_id
            join account a    on a.id = h.account_id
            join connection c on c.id = a.connection_id
            where c.user_id = $1
        )
        select t.n as "matching!", t.selectable as "selectable!", t.total as "matching_total!",
               t.fx_missing as "fx_missing!",
               (ca.n + la.n) as "total!", ca.uncategorized as "uncategorized!"
        from totals t, cash_all ca, lot_all la
        "#
        ),
        user_id,
        f,
    )
    .fetch_one(pool)
    .await?;

    Ok(TransactionCounts {
        matching: row.matching,
        total: row.total,
        uncategorized: row.uncategorized,
        selectable: row.selectable,
        matching_total: row.matching_total,
        fx_missing: row.fx_missing,
    })
}

/// Ids of the cash transactions matching the filters: what "select all shown" and every bulk action run
/// against. Lot rows are dropped because they carry no budget.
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
