//! Per-connection ETF-composition pass, after `price_sync`. Best-effort: a per-instrument error is
//! logged and the pass continues.

use uuid::Uuid;

use crate::error::CoreError;
use crate::provider::CompositionProvider;
use crate::repo::instrument::{InstrumentRow, mark_unresolved, set_composition, set_symbol};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CompositionSyncSummary {
    pub resolved: usize,
    pub fetched: usize,
    pub unresolved: usize,
    pub failed: usize,
}

/// Each fund goes down the chain until a provider has its breakdown. One that has none for it (no
/// symbol, or a page without a breakdown) is marked unresolved and the next is tried; an error ends
/// the pass for that fund, so a flaky provider never hands it over for good.
pub async fn fetch_composition_for_connection(
    pool: &sqlx::PgPool,
    connection_id: Uuid,
    providers: &[Box<dyn CompositionProvider>],
) -> Result<CompositionSyncSummary, CoreError> {
    let mut summary = CompositionSyncSummary::default();
    let keys: Vec<&str> = providers.iter().map(|p| p.key()).collect();
    let instruments =
        composition_eligible_instruments_for_connection(pool, connection_id, &keys).await?;

    for row in instruments {
        let iref = row.instrument_ref();
        for provider in row.chain(providers.iter().map(|p| p.as_ref()), |p| p.key()) {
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
                            "composition resolve failed"
                        );
                        summary.failed += 1;
                        break;
                    }
                },
            };

            match provider.fetch_composition(&symbol).await {
                // Never stored as an empty composition: the fund would leave every provider's pass.
                Ok(comp) if comp.countries.is_empty() && comp.sectors.is_empty() => {
                    let mut conn = pool.acquire().await?;
                    mark_unresolved(&mut conn, row.id, provider.key()).await?;
                    summary.unresolved += 1;
                }
                Ok(comp) => {
                    let mut conn = pool.acquire().await?;
                    set_composition(&mut conn, row.id, &comp).await?;
                    summary.fetched += 1;
                    break;
                }
                // A cached symbol that errors every sync is retried forever, like price_sync's transient errors.
                // A `meta.composition_attempted_at` backoff would bound it.
                Err(e) => {
                    tracing::warn!(
                        provider = provider.key(),
                        instrument_id = %row.id,
                        error = %crate::logs::error_chain(&e),
                        "composition fetch failed"
                    );
                    summary.failed += 1;
                    break;
                }
            }
        }
    }

    Ok(summary)
}

/// Funds due a breakdown that at least one of the providers in use (`keys`) hasn't given up on.
pub async fn composition_eligible_instruments_for_connection(
    pool: &sqlx::PgPool,
    connection_id: Uuid,
    keys: &[&str],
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
          and (i.symbol is not null or i.isin is not null)
          and exists (
            select 1 from unnest($2::text[]) k
            where i.meta->>(k || '_resolution') is distinct from 'unresolved'
          )
          and (
            i.meta->'composition'->>'as_of' is null
            or (i.meta->'composition'->>'as_of')::date < (now() at time zone 'utc')::date - 30
          )
        order by i.name
        "#,
        connection_id,
        keys as &[&str],
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}
