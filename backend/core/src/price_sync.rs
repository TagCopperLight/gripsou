use chrono::Duration;
use uuid::Uuid;

use crate::error::CoreError;
use crate::provider::PriceProvider;
use crate::repo::instrument::{InstrumentRow, ensure_cash, mark_unresolved, set_symbol};
use crate::repo::price::{has_fx_rate, insert_prices, latest_price_ts, market_today};

const REFETCH_DAYS: i64 = 30;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PriceSyncSummary {
    pub resolved: usize,
    pub prices_inserted: usize,
    pub skipped_fresh: usize,
    pub unresolved: usize,
    pub skipped_unlabelled: usize,
    pub failed: usize,
}

async fn ensure_cash_instruments_for_held_currencies(
    conn: &mut sqlx::PgConnection,
    connection_id: Uuid,
) -> Result<(), CoreError> {
    let currencies = sqlx::query_scalar!(
        r#"select cur as "cur!" from connection_fx_currencies($1) cur"#,
        connection_id,
    )
    .fetch_all(&mut *conn)
    .await?;
    for currency in currencies {
        ensure_cash(conn, &currency).await?;
    }
    Ok(())
}

pub async fn fetch_prices_for_connection(
    pool: &sqlx::PgPool,
    connection_id: Uuid,
    providers: &[Box<dyn PriceProvider>],
) -> Result<PriceSyncSummary, CoreError> {
    let mut summary = PriceSyncSummary::default();
    {
        let mut conn = pool.acquire().await?;
        ensure_cash_instruments_for_held_currencies(&mut conn, connection_id).await?;
    }
    let instruments = price_eligible_instruments_for_connection(pool, connection_id).await?;
    for row in instruments {
        fetch_instrument(pool, providers, &row, &mut summary).await?;
    }

    Ok(summary)
}

pub async fn price_eligible_instruments_for_connection(
    pool: &sqlx::PgPool,
    connection_id: Uuid,
) -> Result<Vec<InstrumentRow>, CoreError> {
    let rows = sqlx::query_as!(
        InstrumentRow,
        r#"
        select distinct
               i.id       as "id!",
               i.kind     as "kind!",
               i.symbol,
               i.isin,
               i.name     as "name!",
               i.currency as "currency!",
               i.meta     as "meta!"
        from holding h
        join account a    on a.id = h.account_id
        join instrument i on i.id = h.instrument_id
        where a.connection_id = $1
          and i.kind <> 'cash'
          and h.quantity <> 0

        union

        -- Foreign cash is eligible (its "price" is the FX rate); pivot cash is 1 and has no Yahoo pair.
        select fx.id       as "id!",
               fx.kind     as "kind!",
               fx.symbol,
               fx.isin,
               fx.name     as "name!",
               fx.currency as "currency!",
               fx.meta     as "meta!"
        from connection_fx_currencies($1) cur
        join instrument fx on fx.kind = 'cash' and fx.currency = cur

        order by 5
        "#,
        connection_id,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn ensure_fx_rate(
    pool: &sqlx::PgPool,
    providers: &[Box<dyn PriceProvider>],
    pivot: &str,
    currency: &str,
) -> Result<bool, CoreError> {
    if currency == pivot {
        return Ok(true);
    }
    let row = {
        let mut conn = pool.acquire().await?;
        ensure_cash(&mut conn, currency).await?
    };
    let mut summary = PriceSyncSummary::default();
    fetch_instrument(pool, providers, &row, &mut summary).await?;
    has_fx_rate(pool, currency).await
}

async fn fetch_instrument(
    pool: &sqlx::PgPool,
    providers: &[Box<dyn PriceProvider>],
    row: &InstrumentRow,
    summary: &mut PriceSyncSummary,
) -> Result<(), CoreError> {
    let iref = row.instrument_ref();
    let chain = row.chain_keeping_owner(
        providers
            .iter()
            .map(|p| p.as_ref())
            .filter(|p| p.supports(&iref)),
        |p| p.key(),
    );
    if chain.is_empty() {
        return Ok(());
    }

    let latest = {
        let mut conn = pool.acquire().await?;
        latest_price_ts(&mut conn, row.id).await?
    };
    if latest.map(|ts| ts.date_naive()) == Some(market_today()) {
        summary.skipped_fresh += 1;
        return Ok(());
    }

    for provider in chain {
        let symbol = match row.provider_symbol(provider.key()) {
            Some(s) => s.to_string(),
            None => match provider.resolve_symbol(&iref).await {
                Ok(Some(s)) => {
                    let mut conn = pool.acquire().await?;
                    set_symbol(&mut conn, row.id, provider.key(), &s).await?;
                    summary.resolved += 1;
                    s
                }
                Ok(None) => {
                    let mut conn = pool.acquire().await?;
                    mark_unresolved(&mut conn, row.id, provider.key()).await?;
                    summary.unresolved += 1;
                    continue;
                }
                Err(e) => {
                    tracing::warn!(
                        provider = provider.key(),
                        instrument_id = %row.id,
                        error = %crate::logs::error_chain(&e),
                        "price resolve failed"
                    );
                    summary.failed += 1;
                    return Ok(());
                }
            },
        };
        fetch_from(pool, provider, row, &symbol, latest, summary).await?;
        return Ok(());
    }
    Ok(())
}

async fn fetch_from(
    pool: &sqlx::PgPool,
    provider: &dyn PriceProvider,
    row: &InstrumentRow,
    symbol: &str,
    latest: Option<chrono::DateTime<chrono::Utc>>,
    summary: &mut PriceSyncSummary,
) -> Result<(), CoreError> {
    let since = latest.map(|ts| ts - Duration::days(REFETCH_DAYS));
    match provider.fetch_prices(symbol, since).await {
        Ok(points) => {
            let currency = points
                .first()
                .map(|p| p.currency.clone())
                .unwrap_or_default();
            if currency.is_empty() {
                tracing::warn!(
                    provider = provider.key(),
                    instrument_id = %row.id,
                    symbol = %symbol,
                    points = points.len() as u64,
                    "prices dropped: listing has no currency"
                );
                summary.skipped_unlabelled += points.len();
                return Ok(());
            }
            let batch: Vec<(chrono::DateTime<chrono::Utc>, rust_decimal::Decimal)> =
                points.iter().map(|p| (p.ts, p.unit_price)).collect();
            let mut conn = pool.acquire().await?;
            let written = insert_prices(&mut conn, row.id, &batch, &currency).await?;
            summary.prices_inserted += written as usize;
        }
        Err(e) => {
            tracing::warn!(
                provider = provider.key(),
                instrument_id = %row.id,
                error = %crate::logs::error_chain(&e),
                "price fetch failed"
            );
            summary.failed += 1;
        }
    }
    Ok(())
}
