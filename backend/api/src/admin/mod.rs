pub mod dto;

use crate::error::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{AdminUser, challenge, invite};
use crate::error::ApiError;
use crate::routes::Routes;
use axum::Router;
use gripsou_core::provider_config::{Policy, ProviderKind};
use gripsou_core::repo::invite_token::TokenKind;
use gripsou_core::repo::user::AdminGuarded;
use gripsou_providers::registry::{self, Port};

pub(crate) fn routes() -> Routes {
    Routes::default()
        .get("/users", users)
        .patch("/users/{id}", set_role)
        .delete("/users/{id}", delete_user)
        .post("/users/{id}/reset-link", create_reset_link)
        .post("/invites", create_invite)
        .get("/providers", providers)
        .patch("/providers/{key}", set_provider)
        .patch("/providers/{key}/fields", set_provider_field)
        .get("/settings/budget-ai", budget_ai_settings)
        .patch("/settings/budget-ai", set_budget_ai_settings)
        .get("/settings/budget-ai/usage", budget_ai_usage)
        .get("/settings/budget-ai/models/{provider}", budget_ai_models)
        .put("/settings/budget-ai/prices", set_budget_ai_prices)
}

pub(crate) fn router(state: AppState) -> Router<AppState> {
    routes()
        .into_router()
        .route_layer(axum::middleware::from_fn_with_state(
            state,
            crate::auth::session::require_admin,
        ))
}

pub async fn providers(
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    _: AdminUser,
) -> Json<Vec<dto::Provider>> {
    Json(dto::Provider::all(&jobs.providers(), jobs.context()))
}

pub async fn set_provider(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    _: AdminUser,
    Path(key): Path<String>,
    Json(body): Json<dto::SetProviderReq>,
) -> Result<Json<Vec<dto::Provider>>, ApiError> {
    let entry = registry::entry(&key).ok_or(ApiError::NotFound("provider not found"))?;
    let mut changes = vec![(entry.key(), body.enabled)];
    if body.enabled && entry.kind().policy() == Policy::One {
        changes.extend(
            registry::PROVIDERS
                .iter()
                .filter(|e| e.kind() == entry.kind() && e.key() != entry.key())
                .map(|e| (e.key(), false)),
        );
    }
    let switches = gripsou_core::repo::settings::set_provider_switches(&pool, &changes).await?;
    tracing::info!(provider = %key, enabled = body.enabled, "provider enabled changed");
    jobs.apply_switches(switches);
    Ok(Json(dto::Provider::all(&jobs.providers(), jobs.context())))
}

const MAX_KEY_CHARS: usize = 1000;

pub async fn set_provider_field(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    _: AdminUser,
    Path(key): Path<String>,
    Json(body): Json<dto::SetProviderFieldReq>,
) -> Result<Json<dto::Provider>, ApiError> {
    let entry = registry::entry(&key).ok_or(ApiError::NotFound("provider not found"))?;
    if !entry.about.fields.iter().any(|f| f.key == body.field) {
        return Err(ApiError::NotFound("field not found"));
    }
    let value = body
        .value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    if value.is_some_and(|v| v.chars().count() > MAX_KEY_CHARS) {
        return Err(ApiError::bad_request("value too long"));
    }
    let config =
        gripsou_core::repo::provider_config::set_field(&pool, &jobs.key, &key, &body.field, value)
            .await?;
    let removed = config.get(&key, &body.field).is_none();
    tracing::info!(
        provider = %key,
        field = %body.field,
        action = if removed { "removed" } else { "set" },
        "provider setting changed"
    );
    jobs.apply_config(config);
    Ok(Json(dto::Provider::new(
        entry,
        &jobs.providers(),
        jobs.context(),
    )))
}

pub async fn budget_ai_settings(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    _: AdminUser,
) -> Result<Json<dto::BudgetAiSettingsDto>, ApiError> {
    let model = gripsou_core::repo::settings::budget_ai_model(&pool).await?;
    let entry = jobs.providers().categorizer_entry();
    let default_model = entry.and_then(|e| match e.port {
        Port::Categorize { default_model, .. } => Some(default_model),
        _ => None,
    });
    Ok(Json(dto::BudgetAiSettingsDto {
        provider: entry.map(|e| e.key()),
        model,
        default_model,
    }))
}

pub async fn set_budget_ai_settings(
    State(pool): State<PgPool>,
    _: AdminUser,
    Json(body): Json<dto::SetBudgetAiSettingsReq>,
) -> Result<StatusCode, ApiError> {
    let model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty());
    gripsou_core::repo::settings::set_budget_ai_model(&pool, model).await?;
    tracing::info!(model = model.unwrap_or(""), "ai settings changed");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn budget_ai_models(
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    _: AdminUser,
    Path(provider): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    if registry::entry(&provider).is_none_or(|e| e.kind() != ProviderKind::Categorize) {
        return Err(ApiError::NotFound("unknown provider"));
    }
    match jobs.providers().categorizer_models(&provider).await {
        Some(Ok(models)) => Ok(Json(models)),
        Some(Err(e)) => {
            tracing::warn!(provider = %provider, error = %gripsou_core::logs::error_chain(&e), "ai model list failed");
            Err(ApiError::BadGateway(
                "the provider did not list its models".into(),
            ))
        }
        None => Err(ApiError::Conflict("provider has no API key on this server")),
    }
}

pub async fn budget_ai_usage(
    State(pool): State<PgPool>,
    _: AdminUser,
) -> Result<Json<dto::BudgetAiUsageDto>, ApiError> {
    let report = gripsou_core::budget::ai_cost::usage_report(&pool).await?;
    let money = |d: Decimal| d.round_dp(4).normalize().to_string();
    Ok(Json(dto::BudgetAiUsageDto {
        currency: "USD",
        models: report
            .models
            .into_iter()
            .map(|m| dto::BudgetAiModelUsageDto {
                model: m.model,
                runs: m.runs,
                runs_without_usage: m.runs_without_usage,
                tokens_in: m.tokens_in,
                tokens_out: m.tokens_out,
                price_in: m.price.as_ref().map(|p| p.input.to_string()),
                price_out: m.price.as_ref().map(|p| p.output.to_string()),
                cost: m.cost.map(money),
            })
            .collect(),
        total_cost: money(report.total_cost),
    }))
}

pub async fn set_budget_ai_prices(
    State(pool): State<PgPool>,
    _: AdminUser,
    Json(body): Json<std::collections::BTreeMap<String, dto::BudgetAiPriceReq>>,
) -> Result<StatusCode, ApiError> {
    let parse = |model: &str, v: &str| {
        v.trim()
            .parse::<Decimal>()
            .ok()
            .filter(|d| *d >= Decimal::ZERO)
            .map(|d| if d.is_zero() { Decimal::ZERO } else { d })
            .ok_or_else(|| ApiError::BadRequest(format!("invalid price for {model}: {v:?}")))
    };
    let mut prices = gripsou_core::repo::settings::ModelPrices::new();
    for (model, p) in &body {
        let model = model.trim();
        if model.is_empty() {
            return Err(ApiError::bad_request("empty model key"));
        }
        prices.insert(
            model.to_string(),
            gripsou_core::repo::settings::ModelPrice {
                input: parse(model, &p.input)?,
                output: parse(model, &p.output)?,
            },
        );
    }
    gripsou_core::repo::settings::set_budget_ai_prices(&pool, &prices).await?;
    tracing::info!(models = prices.len() as u64, "ai prices changed");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn users(
    State(pool): State<PgPool>,
    AdminUser { user_id }: AdminUser,
) -> Result<Json<Vec<dto::User>>, ApiError> {
    let rows = gripsou_core::repo::user::list(&pool).await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| dto::User::from_row(r, user_id))
            .collect(),
    ))
}

pub async fn create_invite(
    State(pool): State<PgPool>,
    AdminUser { user_id }: AdminUser,
) -> Result<(StatusCode, Json<dto::InviteLinkResp>), ApiError> {
    let raw = invite::mint(&pool, TokenKind::Invite, None, user_id).await?;
    tracing::info!("invite created");
    Ok((
        StatusCode::CREATED,
        Json(dto::InviteLinkResp { token: raw }),
    ))
}

pub async fn create_reset_link(
    State(pool): State<PgPool>,
    AdminUser { user_id }: AdminUser,
    Path(id): Path<Uuid>,
    Json(body): Json<crate::auth::dto::ReauthTokenReq>,
) -> Result<(StatusCode, Json<dto::InviteLinkResp>), ApiError> {
    if id == user_id {
        return Err(ApiError::bad_request(
            "cannot create a reset link for yourself",
        ));
    }
    gripsou_core::repo::user::profile_by_id(&pool, id)
        .await?
        .ok_or(ApiError::NotFound("user not found"))?;
    challenge::spend_reauth(&pool, user_id, &body.reauth).await?;
    let raw = invite::mint(&pool, TokenKind::Reset, Some(id), user_id).await?;
    tracing::info!(target_user_id = %id, "reset link created");
    Ok((
        StatusCode::CREATED,
        Json(dto::InviteLinkResp { token: raw }),
    ))
}

pub async fn set_role(
    State(pool): State<PgPool>,
    AdminUser { user_id }: AdminUser,
    Path(id): Path<Uuid>,
    Json(body): Json<dto::SetRoleReq>,
) -> Result<StatusCode, ApiError> {
    if id == user_id {
        return Err(ApiError::Conflict("cannot change your own role"));
    }
    match gripsou_core::repo::user::set_role(&pool, id, body.role).await? {
        AdminGuarded::Done => {}
        AdminGuarded::NotFound => return Err(ApiError::NotFound("user not found")),
        AdminGuarded::LastAdmin => return Err(ApiError::Conflict("cannot demote the last admin")),
    }
    tracing::info!(target_user_id = %id, role = %body.role, "user role changed");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_user(
    State(pool): State<PgPool>,
    _: AdminUser,
    Path(id): Path<Uuid>,
    Json(body): Json<dto::DeleteUserReq>,
) -> Result<StatusCode, ApiError> {
    let target = gripsou_core::repo::user::profile_by_id(&pool, id)
        .await?
        .ok_or(ApiError::NotFound("user not found"))?;
    if body.email.trim().to_lowercase() != target.email.to_lowercase() {
        return Err(ApiError::bad_request("email does not match user"));
    }
    match gripsou_core::repo::user::delete_user(&pool, id).await? {
        AdminGuarded::Done => {}
        AdminGuarded::NotFound => return Err(ApiError::NotFound("user not found")),
        AdminGuarded::LastAdmin => return Err(ApiError::Conflict("cannot delete the last admin")),
    }
    tracing::info!(target_user_id = %id, "user deleted");
    Ok(StatusCode::NO_CONTENT)
}
