use crate::error::Json;
use axum::extract::State;
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::auth::dto;
use crate::error::ApiError;
use gripsou_core::repo::{prefs, user};

#[derive(serde::Deserialize, ts_rs::TS)]
#[serde(transparent)]
pub struct UpdatePrefsReq(
    #[ts(type = "{ [K in keyof UserPrefs]?: UserPrefs[K] | null }")]
    pub  serde_json::Map<String, serde_json::Value>,
);

pub async fn update_prefs(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
    Json(UpdatePrefsReq(patch)): Json<UpdatePrefsReq>,
) -> Result<Json<dto::SessionUser>, ApiError> {
    let before = prefs::get(&pool, user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if let Some(currency) = patch.get("currency").and_then(|v| v.as_str())
        && prefs::valid_currency(currency)
        && currency != before.currency
    {
        fetch_reporting_rate(&pool, &jobs, user_id, currency).await?;
    }
    match prefs::patch_prefs(&pool, user_id, &patch).await {
        Ok(true) => {}
        Ok(false) => return Err(ApiError::Unauthorized),
        Err(prefs::PrefsError::Invalid(msg)) => return Err(ApiError::BadRequest(msg)),
        Err(prefs::PrefsError::NoRate(currency)) => {
            tracing::warn!(user_id = %user_id, currency, "currency change refused: no rate");
            return Err(ApiError::BadGateway(format!(
                "no exchange rate into {currency} right now"
            )));
        }
        Err(prefs::PrefsError::Core(e)) => return Err(ApiError::internal(e)),
    }
    let profile = user::profile_by_id(&pool, user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let (was_enabled, enabled) = (before.budget_ai_enabled, profile.prefs.budget_ai_enabled);
    if enabled != was_enabled {
        tracing::info!(user_id = %user_id, enabled, "ai opt-in changed");
    }
    if enabled && !was_enabled {
        gripsou_jobs::request_categorize(pool.clone(), jobs.clone(), user_id);
    }
    Ok(Json(dto::SessionUser::from_profile(&profile)))
}

const RATE_FETCH_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

async fn fetch_reporting_rate(
    pool: &PgPool,
    jobs: &gripsou_jobs::Deps,
    user_id: Uuid,
    currency: &str,
) -> Result<(), ApiError> {
    let providers = jobs.providers();
    let fetch =
        gripsou_core::price_sync::ensure_fx_rate(pool, providers.prices(), jobs.pivot(), currency);
    if let Ok(ready) = tokio::time::timeout(RATE_FETCH_LIMIT, fetch).await
        && ready?
    {
        tracing::info!(user_id = %user_id, currency, "reporting rate ready");
    }
    Ok(())
}
