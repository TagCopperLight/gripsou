//! Provider keys live in the same row but are encrypted, in `repo::provider_config`.

use sqlx::types::Json;

use crate::error::CoreError;
use crate::provider_config::Switches;

/// Never displayed; the Yahoo provider builds `{currency}{pivot}=X` symbols from it.
pub async fn base_currency(pool: &sqlx::PgPool) -> Result<String, CoreError> {
    let row = sqlx::query!(
        r#"
        select base_currency as "base_currency!"
        from app_settings
        where id = 1
        "#,
    )
    .fetch_one(pool)
    .await?;
    Ok(row.base_currency)
}

/// The admin's model for the categoriser in use; `None` is that provider's default.
pub async fn budget_ai_model(pool: &sqlx::PgPool) -> Result<Option<String>, CoreError> {
    let model = sqlx::query_scalar!("select budget_ai_model from app_settings where id = 1")
        .fetch_one(pool)
        .await?;
    Ok(model)
}

pub async fn set_budget_ai_model(
    pool: &sqlx::PgPool,
    model: Option<&str>,
) -> Result<(), CoreError> {
    sqlx::query!(
        "update app_settings set budget_ai_model = $1 where id = 1",
        model,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// USD per million tokens.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModelPrice {
    #[serde(rename = "in", with = "rust_decimal::serde::str")]
    pub input: rust_decimal::Decimal,
    #[serde(rename = "out", with = "rust_decimal::serde::str")]
    pub output: rust_decimal::Decimal,
}

pub type ModelPrices = std::collections::BTreeMap<String, ModelPrice>;

pub async fn budget_ai_prices(pool: &sqlx::PgPool) -> Result<ModelPrices, CoreError> {
    let row = sqlx::query!(
        r#"select budget_ai_prices as "prices: sqlx::types::Json<ModelPrices>" from app_settings where id = 1"#
    )
    .fetch_one(pool)
    .await?;
    Ok(row.prices.0)
}

pub async fn set_budget_ai_prices(
    pool: &sqlx::PgPool,
    prices: &ModelPrices,
) -> Result<(), CoreError> {
    sqlx::query!(
        "update app_settings set budget_ai_prices = $1 where id = 1",
        Json(prices) as _,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The catalog itself is in code (`gripsou_providers::registry::PROVIDERS`).
pub async fn provider_switches(pool: &sqlx::PgPool) -> Result<Switches, CoreError> {
    let switches = sqlx::query_scalar!(
        r#"select provider_enabled as "s!: Json<Switches>" from app_settings where id = 1"#
    )
    .fetch_one(pool)
    .await?;
    Ok(switches.0)
}

/// Writes every change at once, so switching on one provider of a `One` kind and off the others
/// is never seen half done.
pub async fn set_provider_switches(
    pool: &sqlx::PgPool,
    changes: &[(&str, bool)],
) -> Result<Switches, CoreError> {
    let patch: std::collections::BTreeMap<&str, bool> = changes.iter().copied().collect();
    let switches = sqlx::query_scalar!(
        r#"
        update app_settings set provider_enabled = provider_enabled || $1
        where id = 1
        returning provider_enabled as "s!: Json<Switches>"
        "#,
        Json(&patch) as _,
    )
    .fetch_one(pool)
    .await?;
    Ok(switches.0)
}
