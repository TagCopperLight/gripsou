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

/// Answers every provider: switching on one of a `One` kind switches the others off.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::*;
    use sqlx::PgPool;

    #[gripsou_core::testkit::db_test]
    async fn every_admin_route_refuses_a_member(pool: PgPool) {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        seed_user(&pool, "member@t.local").await;
        let token = login_token(&pool, "member@t.local", PASSWORD).await;
        let passkeys = crate::Passkeys::parse(Some("https://gripsou.test")).unwrap();
        let app = crate::router(
            pool,
            &std::env::temp_dir(),
            deps(),
            passkeys,
            crate::setup::Setup::closed(),
        );
        let id = Uuid::new_v4().to_string();
        for (method, path) in routes().list() {
            let path = format!("/api{path}")
                .split('/')
                .map(|seg| {
                    if seg.starts_with('{') {
                        id.as_str()
                    } else {
                        seg
                    }
                })
                .collect::<Vec<_>>()
                .join("/");
            let status = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(&path)
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap()
                .status();
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        }
    }

    fn provider_dto(provider: &str, fields: &[(&str, &str)]) -> (dto::Provider, registry::Context) {
        let mut c = gripsou_core::provider_config::ProviderConfig::default();
        for (f, v) in fields {
            c.set(provider, f, Some(v.to_string()));
        }
        let ctx = registry::Context {
            public_url: "https://g.example/".into(),
            pivot: "EUR".into(),
        };
        let providers = registry::Providers::build(c, Default::default(), &ctx);
        let dto = dto::Provider::new(registry::entry(provider).unwrap(), &providers, &ctx);
        (dto, ctx)
    }

    #[test]
    fn provider_dto_never_carries_a_secret() {
        let (dto, _) = provider_dto(
            "powens",
            &[("client_id", "id-1"), ("client_secret", "hunter2")],
        );
        let json = serde_json::to_string(&dto).unwrap();
        assert!(!json.contains("hunter2"), "{json}");
        assert!(json.contains(r#""value":"id-1""#), "{json}");
    }

    #[test]
    fn a_bank_provider_is_ready_without_its_webhook_secret() {
        let (partial, _) =
            provider_dto("powens", &[("client_id", "id"), ("domain", "x.biapi.pro")]);
        assert!(!partial.ready && !partial.in_use);
        let (dto, ctx) = provider_dto(
            "powens",
            &[
                ("client_id", "id"),
                ("domain", "x.biapi.pro"),
                ("client_secret", "s"),
            ],
        );
        assert_eq!(dto.kind, ProviderKind::Bank);
        assert!(dto.ready && dto.in_use);
        assert_eq!(dto.return_address, Some(ctx.callback_url()));
        assert_eq!(
            dto.return_address.as_deref(),
            Some("https://g.example/connections/callback")
        );
    }

    #[test]
    fn a_provider_without_fields_is_in_use_by_default() {
        let (yahoo, _) = provider_dto("yahoo", &[]);
        assert_eq!(yahoo.kind, ProviderKind::Prices);
        assert!(yahoo.enabled && yahoo.ready && yahoo.in_use);
        assert_eq!(yahoo.return_address, None);
    }

    #[test]
    fn logos_need_the_brandfetch_client_id() {
        let (none, _) = provider_dto("brandfetch", &[]);
        assert_eq!(none.kind, ProviderKind::Logos);
        assert!(none.enabled && !none.ready);
        assert!(provider_dto("brandfetch", &[("client_id", "c")]).0.in_use);
    }

    #[test]
    fn a_categoriser_starts_off() {
        let (jev, _) = provider_dto("jev", &[("api_key", "k")]);
        assert_eq!(jev.kind, ProviderKind::Categorize);
        assert!(jev.ready && !jev.enabled && !jev.in_use);
    }

    fn set_field<'a>(
        pool: &'a PgPool,
        jobs: &std::sync::Arc<gripsou_jobs::Deps>,
        admin: Uuid,
        provider: &str,
        field: &str,
        value: &str,
    ) -> impl std::future::Future<Output = Result<Json<dto::Provider>, ApiError>> + 'a {
        set_provider_field(
            State(pool.clone()),
            State(jobs.clone()),
            AdminUser { user_id: admin },
            Path(provider.to_string()),
            Json(dto::SetProviderFieldReq {
                field: field.into(),
                value: Some(value.into()),
            }),
        )
    }

    #[gripsou_core::testkit::db_test]
    async fn saving_the_last_bank_key_answers_ready(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let jobs = deps();
        for (field, value) in [
            ("client_id", "id"),
            ("domain", "x.biapi.pro"),
            ("client_secret", "s"),
        ] {
            let ready = set_field(&pool, &jobs, admin, "powens", field, value)
                .await
                .unwrap()
                .0
                .ready;
            assert_eq!(ready, field == "client_secret", "{field}");
        }
        assert!(jobs.providers().account("powens").is_some(), "applied live");
    }

    #[gripsou_core::testkit::db_test]
    async fn a_field_is_trimmed_removed_by_a_blank_and_refused_when_unknown(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let jobs = deps();
        let stored = || async {
            gripsou_core::repo::provider_config::load(
                &pool,
                &gripsou_core::testkit::encryption_key(),
            )
            .await
            .unwrap()
            .config
            .get("jev", "api_key")
            .map(str::to_string)
        };
        set_field(&pool, &jobs, admin, "jev", "api_key", "  k  ")
            .await
            .unwrap();
        assert_eq!(stored().await.as_deref(), Some("k"));
        set_field(&pool, &jobs, admin, "jev", "api_key", "   ")
            .await
            .unwrap();
        assert_eq!(stored().await, None, "blank removes");
        for (p, f) in [("nope", "api_key"), ("jev", "nope"), ("yahoo", "api_key")] {
            let err = set_field(&pool, &jobs, admin, p, f, "x").await.unwrap_err();
            assert_eq!(err.status(), StatusCode::NOT_FOUND, "{p}.{f}");
        }
        let err = set_field(&pool, &jobs, admin, "jev", "api_key", &"x".repeat(1001))
            .await
            .unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    }

    async fn switch(
        pool: &PgPool,
        jobs: &std::sync::Arc<gripsou_jobs::Deps>,
        admin: Uuid,
        key: &str,
        enabled: bool,
    ) -> Result<Vec<dto::Provider>, ApiError> {
        set_provider(
            State(pool.clone()),
            State(jobs.clone()),
            AdminUser { user_id: admin },
            Path(key.to_string()),
            Json(dto::SetProviderReq { enabled }),
        )
        .await
        .map(|j| j.0)
    }

    fn enabled(list: &[dto::Provider], key: &str) -> bool {
        list.iter().find(|p| p.key == key).unwrap().enabled
    }

    #[gripsou_core::testkit::db_test]
    async fn any_provider_switches_idempotently_and_live(pool: PgPool) {
        let admin = seed_admin(&pool, "admin@t.local").await;
        let jobs = deps();
        for key in ["powens", "yahoo", "boursorama", "brandfetch"] {
            assert!(!enabled(
                &switch(&pool, &jobs, admin, key, false).await.unwrap(),
                key
            ));
            assert!(!enabled(
                &switch(&pool, &jobs, admin, key, false).await.unwrap(),
                key
            ));
        }
        assert!(jobs.providers().prices().is_empty(), "applied live");
        let saved = gripsou_core::repo::settings::provider_switches(&pool)
            .await
            .unwrap();
        assert!(!saved.is_on("yahoo", ProviderKind::Prices), "saved");

        let list = switch(&pool, &jobs, admin, "yahoo", true).await.unwrap();
        assert!(enabled(&list, "yahoo"));
        assert_eq!(jobs.providers().prices().len(), 1);
    }

    #[gripsou_core::testkit::db_test]
    async fn switching_a_categoriser_on_and_off(pool: PgPool) {
        let admin = seed_admin(&pool, "admin@t.local").await;
        let jobs = deps();
        assert!(enabled(
            &switch(&pool, &jobs, admin, "jev", true).await.unwrap(),
            "jev"
        ));
        assert!(!enabled(
            &switch(&pool, &jobs, admin, "jev", false).await.unwrap(),
            "jev"
        ));
    }

    #[gripsou_core::testkit::db_test]
    async fn set_provider_unknown_key_is_404(pool: PgPool) {
        let admin = seed_admin(&pool, "admin@t.local").await;
        let err = switch(&pool, &deps(), admin, "nope", true)
            .await
            .unwrap_err();
        assert_eq!(err.status(), StatusCode::NOT_FOUND);
    }

    #[gripsou_core::testkit::db_test]
    async fn create_invite_writes_invite_row(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let who = principal_for(&pool, "a@t.local", PASSWORD).await;
        let resp = create_invite(
            State(pool.clone()),
            AdminUser {
                user_id: who.user_id,
            },
        )
        .await
        .expect("ok");
        assert_eq!(resp.0, StatusCode::CREATED);
        assert!(!resp.1.0.token.is_empty());

        let (kind, target): (String, Option<Uuid>) =
            sqlx::query_as("select type, user_id from invite_token where created_by = $1")
                .bind(admin)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(kind, "invite");
        assert_eq!(target, None);

        let stored_token: String =
            sqlx::query_scalar("select token from invite_token where created_by = $1")
                .bind(admin)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_ne!(stored_token, resp.1.0.token, "raw token must not be stored");
    }

    #[gripsou_core::testkit::db_test]
    async fn create_reset_link_stores_target_user(pool: PgPool) {
        seed_admin(&pool, "a@t.local").await;
        let target = seed_user(&pool, "target@t.local").await;
        let who = principal_for(&pool, "a@t.local", PASSWORD).await;

        let reauth = reauth_token(&pool, &who, PASSWORD).await;
        let resp = create_reset_link(
            State(pool.clone()),
            AdminUser {
                user_id: who.user_id,
            },
            Path(target),
            Json(crate::auth::dto::ReauthTokenReq { reauth }),
        )
        .await
        .expect("ok");
        assert_eq!(resp.0, StatusCode::CREATED);

        let (kind, stored): (String, Option<Uuid>) =
            sqlx::query_as("select type, user_id from invite_token where type = 'reset'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(kind, "reset");
        assert_eq!(stored, Some(target));

        let stored_token: String =
            sqlx::query_scalar("select token from invite_token where type = 'reset'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_ne!(stored_token, resp.1.0.token, "raw token must not be stored");
    }

    #[gripsou_core::testkit::db_test]
    async fn create_reset_link_needs_a_reauth_and_another_user(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let target = seed_user(&pool, "target@t.local").await;
        let who = principal_for(&pool, "a@t.local", PASSWORD).await;
        let create = |id, reauth: &str| {
            create_reset_link(
                State(pool.clone()),
                AdminUser {
                    user_id: who.user_id,
                },
                Path(id),
                Json(crate::auth::dto::ReauthTokenReq {
                    reauth: reauth.into(),
                }),
            )
        };

        let err = create(target, "forged").await.unwrap_err();
        assert_eq!(err.status(), StatusCode::FORBIDDEN);
        let reauth = reauth_token(&pool, &who, PASSWORD).await;
        let err = create(admin, &reauth).await.unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
        let (status, _) = create(target, &reauth).await.expect("ok");
        assert_eq!(status, StatusCode::CREATED);
        let err = create(target, &reauth).await.unwrap_err();
        assert_eq!(err.status(), StatusCode::FORBIDDEN);
    }

    #[gripsou_core::testkit::db_test]
    async fn delete_user_rejects_mismatched_email(pool: PgPool) {
        seed_admin(&pool, "a@t.local").await;
        let target = seed_user(&pool, "target@t.local").await;
        let who = principal_for(&pool, "a@t.local", PASSWORD).await;

        let err = delete_user(
            State(pool.clone()),
            AdminUser {
                user_id: who.user_id,
            },
            Path(target),
            Json(dto::DeleteUserReq {
                email: "wrong@t.local".into(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
        assert!(
            gripsou_core::repo::user::profile_by_id(&pool, target)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[gripsou_core::testkit::db_test]
    async fn set_role_promotes_and_demotes_another_user(pool: PgPool) {
        seed_admin(&pool, "a@t.local").await;
        let target = seed_user(&pool, "b@t.local").await;
        let who = principal_for(&pool, "a@t.local", PASSWORD).await;
        let set = |role| {
            set_role(
                State(pool.clone()),
                AdminUser {
                    user_id: who.user_id,
                },
                Path(target),
                Json(dto::SetRoleReq { role }),
            )
        };
        let role_of = || async {
            gripsou_core::repo::user::profile_by_id(&pool, target)
                .await
                .unwrap()
                .unwrap()
                .role
        };

        assert_eq!(set(Role::Admin).await.unwrap(), StatusCode::NO_CONTENT);
        assert_eq!(role_of().await, Role::Admin);
        assert_eq!(set(Role::User).await.unwrap(), StatusCode::NO_CONTENT);
        assert_eq!(role_of().await, Role::User);
    }

    #[gripsou_core::testkit::db_test]
    async fn set_role_refuses_your_own(pool: PgPool) {
        seed_admin(&pool, "a@t.local").await;
        seed_admin(&pool, "b@t.local").await;
        let who = principal_for(&pool, "a@t.local", PASSWORD).await;
        let err = set_role(
            State(pool.clone()),
            AdminUser {
                user_id: who.user_id,
            },
            Path(who.user_id),
            Json(dto::SetRoleReq { role: Role::User }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.status(), StatusCode::CONFLICT);
    }

    #[gripsou_core::testkit::db_test]
    async fn delete_user_refuses_last_admin(pool: PgPool) {
        let admin = seed_admin(&pool, "boss@t.local").await;
        let who = principal_for(&pool, "boss@t.local", PASSWORD).await;

        let err = delete_user(
            State(pool.clone()),
            AdminUser {
                user_id: who.user_id,
            },
            Path(admin),
            Json(dto::DeleteUserReq {
                email: "boss@t.local".into(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.status(), StatusCode::CONFLICT);
    }

    #[gripsou_core::testkit::db_test]
    async fn delete_user_removes_target(pool: PgPool) {
        seed_admin(&pool, "a@t.local").await;
        let target = seed_user(&pool, "target@t.local").await;
        let who = principal_for(&pool, "a@t.local", PASSWORD).await;

        let ok = delete_user(
            State(pool.clone()),
            AdminUser {
                user_id: who.user_id,
            },
            Path(target),
            Json(dto::DeleteUserReq {
                email: "TARGET@t.local".into(),
            }),
        )
        .await
        .expect("ok");
        assert_eq!(ok, StatusCode::NO_CONTENT);
        assert!(
            gripsou_core::repo::user::profile_by_id(&pool, target)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[gripsou_core::testkit::db_test]
    async fn budget_ai_models_rejects_unknown_provider(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let err = budget_ai_models(
            State(deps()),
            AdminUser { user_id: admin },
            Path("nope".into()),
        )
        .await
        .expect_err("not found");
        assert_eq!(err.status(), StatusCode::NOT_FOUND);
    }

    #[gripsou_core::testkit::db_test]
    async fn budget_ai_settings_name_the_categoriser_in_use(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let jobs = deps();
        let read = || {
            budget_ai_settings(
                State(pool.clone()),
                State(jobs.clone()),
                AdminUser { user_id: admin },
            )
        };
        let off = read().await.unwrap().0;
        assert_eq!((off.provider, off.default_model), (None, None));

        set_field(&pool, &jobs, admin, "jev", "api_key", "k")
            .await
            .unwrap();
        switch(&pool, &jobs, admin, "jev", true).await.unwrap();
        let on = read().await.unwrap().0;
        assert_eq!(on.provider, Some("jev"));
        assert_eq!(on.default_model, Some("jev-latest"));
    }

    #[gripsou_core::testkit::db_test]
    async fn the_ai_model_is_trimmed_and_a_blank_clears_it(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let set = |model: &str| {
            set_budget_ai_settings(
                State(pool.clone()),
                AdminUser { user_id: admin },
                Json(dto::SetBudgetAiSettingsReq {
                    model: Some(model.into()),
                }),
            )
        };
        assert_eq!(set(" some-model ").await.unwrap(), StatusCode::NO_CONTENT);
        let model = || gripsou_core::repo::settings::budget_ai_model(&pool);
        assert_eq!(model().await.unwrap().as_deref(), Some("some-model"));
        set("  ").await.unwrap();
        assert_eq!(model().await.unwrap(), None);
    }

    use std::collections::BTreeMap;

    fn price(i: &str, o: &str) -> dto::BudgetAiPriceReq {
        dto::BudgetAiPriceReq {
            input: i.into(),
            output: o.into(),
        }
    }

    #[gripsou_core::testkit::db_test]
    async fn prices_then_usage(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        for (tin, tout, complete) in [(9_495_459_i64, 4_484_808_i64, true), (0, 0, false)] {
            sqlx::query(
                "insert into budget_ai_run \
                 (user_id, model, tokens_in, tokens_out, usage_complete, outcome) \
                 values ($1, 'jev:jev-latest', $2, $3, $4, 'ok')",
            )
            .bind(admin)
            .bind(tin)
            .bind(tout)
            .bind(complete)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "insert into budget_ai_run (user_id, model, tokens_in, tokens_out, outcome) \
             values ($1, 'alpha:x', 10, 10, 'ok')",
        )
        .bind(admin)
        .execute(&pool)
        .await
        .unwrap();

        let status = set_budget_ai_prices(
            State(pool.clone()),
            AdminUser { user_id: admin },
            Json(BTreeMap::from([
                ("jev:jev-latest".to_string(), price("0.042", "0")),
                ("unused:m".to_string(), price("1", "1")),
            ])),
        )
        .await
        .expect("prices saved");
        assert_eq!(status, StatusCode::NO_CONTENT);

        let v = serde_json::to_value(
            budget_ai_usage(State(pool.clone()), AdminUser { user_id: admin })
                .await
                .expect("usage")
                .0,
        )
        .unwrap();
        // 9.495459 * 0.042 = 0.398809278 → 0.3988
        assert_eq!(
            v,
            serde_json::json!({
                "currency": "USD",
                "models": [
                    {"model": "alpha:x", "runs": 1, "runsWithoutUsage": 0,
                     "tokensIn": 10, "tokensOut": 10,
                     "priceIn": null, "priceOut": null, "cost": null},
                    {"model": "jev:jev-latest", "runs": 2, "runsWithoutUsage": 1,
                     "tokensIn": 9495459, "tokensOut": 4484808,
                     "priceIn": "0.042", "priceOut": "0", "cost": "0.3988"}
                ],
                "totalCost": "0.3988"
            })
        );
    }

    #[gripsou_core::testkit::db_test]
    async fn usage_with_no_runs_totals_zero(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        let v = serde_json::to_value(
            budget_ai_usage(State(pool.clone()), AdminUser { user_id: admin })
                .await
                .expect("usage")
                .0,
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"currency": "USD", "models": [], "totalCost": "0"})
        );
    }

    #[gripsou_core::testkit::db_test]
    async fn bad_prices_are_a_400_and_change_nothing(pool: PgPool) {
        let admin = seed_admin(&pool, "a@t.local").await;
        for (i, o) in [
            ("-1", "0"),
            ("0", "-0.1"),
            ("abc", "0"),
            ("", "0"),
            ("0", "1e3x"),
        ] {
            let err = set_budget_ai_prices(
                State(pool.clone()),
                AdminUser { user_id: admin },
                Json(BTreeMap::from([("m:x".to_string(), price(i, o))])),
            )
            .await
            .expect_err("rejected");
            assert_eq!(err.status(), StatusCode::BAD_REQUEST, "{i} / {o}");
        }
        assert!(
            gripsou_core::repo::settings::budget_ai_prices(&pool)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
