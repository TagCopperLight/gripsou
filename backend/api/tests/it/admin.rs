use crate::kit::*;
use axum::http::StatusCode;
use gripsou_core::provider_config::{ProviderConfig, ProviderKind};
use gripsou_jobs::Deps;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

const ADMIN_ROUTES: [(&str, &str); 13] = [
    ("GET", "/users"),
    ("PATCH", "/users/{id}"),
    ("DELETE", "/users/{id}"),
    ("POST", "/users/{id}/reset-link"),
    ("POST", "/invites"),
    ("GET", "/providers"),
    ("PATCH", "/providers/{key}"),
    ("PATCH", "/providers/{key}/fields"),
    ("GET", "/settings/budget-ai"),
    ("PATCH", "/settings/budget-ai"),
    ("GET", "/settings/budget-ai/usage"),
    ("GET", "/settings/budget-ai/models/{provider}"),
    ("PUT", "/settings/budget-ai/prices"),
];

struct Admin {
    id: Uuid,
    token: String,
    app: axum::Router,
}

impl Admin {
    async fn seed(pool: &PgPool, email: &str) -> Admin {
        Self::seed_with(pool, email, deps()).await
    }

    async fn seed_with(pool: &PgPool, email: &str, jobs: Arc<Deps>) -> Admin {
        let id = seed_admin(pool, email).await;
        Admin {
            id,
            token: session_token(pool, id).await,
            app: app_with(pool, jobs, gripsou_api::setup::Setup::closed()),
        }
    }

    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        call(
            &self.app,
            method,
            &format!("/api{path}"),
            Some(&self.token),
            body,
        )
        .await
    }

    async fn set_field(&self, provider: &str, field: &str, value: &str) -> (StatusCode, Value) {
        self.send(
            "PATCH",
            &format!("/providers/{provider}/fields"),
            Some(json!({ "field": field, "value": value })),
        )
        .await
    }

    async fn switch(&self, key: &str, enabled: bool) -> (StatusCode, Value) {
        self.send(
            "PATCH",
            &format!("/providers/{key}"),
            Some(json!({ "enabled": enabled })),
        )
        .await
    }

    async fn reauth(&self) -> String {
        let (status, body) = self
            .send(
                "POST",
                "/auth/reauth",
                Some(json!({ "password": PASSWORD })),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        body["reauth"].as_str().unwrap().to_string()
    }

    async fn reset_link(&self, target: Uuid, reauth: &str) -> (StatusCode, Value) {
        self.send(
            "POST",
            &format!("/users/{target}/reset-link"),
            Some(json!({ "reauth": reauth })),
        )
        .await
    }

    async fn delete_user(&self, target: Uuid, email: &str) -> StatusCode {
        self.send(
            "DELETE",
            &format!("/users/{target}"),
            Some(json!({ "email": email })),
        )
        .await
        .0
    }

    async fn set_role(&self, target: Uuid, role: &str) -> StatusCode {
        self.send(
            "PATCH",
            &format!("/users/{target}"),
            Some(json!({ "role": role })),
        )
        .await
        .0
    }

    async fn set_prices(&self, prices: Value) -> StatusCode {
        self.send("PUT", "/settings/budget-ai/prices", Some(prices))
            .await
            .0
    }
}

fn enabled(list: &Value, key: &str) -> bool {
    provider(list, key)["enabled"].as_bool().unwrap()
}

fn provider<'a>(list: &'a Value, key: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == key)
        .unwrap()
}

async fn provider_dto(pool: &PgPool, key: &str, fields: &[(&str, &str)]) -> Value {
    let mut config = ProviderConfig::default();
    for (f, v) in fields {
        config.set(key, f, Some(v.to_string()));
    }
    let jobs = Arc::new(Deps::build(
        gripsou_core::testkit::encryption_key(),
        "EUR".into(),
        "https://g.example/".into(),
        config,
        Default::default(),
    ));
    let admin = Admin::seed_with(pool, &format!("{}@t.local", Uuid::new_v4()), jobs).await;
    let (status, list) = admin.send("GET", "/providers", None).await;
    assert_eq!(status, StatusCode::OK);
    provider(&list, key).clone()
}

fn kind(kind: ProviderKind) -> Value {
    serde_json::to_value(kind).unwrap()
}

async fn profile(pool: &PgPool, id: Uuid) -> Option<gripsou_core::repo::user::UserProfile> {
    gripsou_core::repo::user::profile_by_id(pool, id)
        .await
        .unwrap()
}

#[gripsou_core::testkit::db_test]
async fn every_admin_route_refuses_a_member(pool: PgPool) {
    seed_user(&pool, "member@t.local").await;
    let token = login_token(&pool, "member@t.local", PASSWORD).await;
    let app = app(&pool);
    let id = Uuid::new_v4().to_string();
    for (method, path) in ADMIN_ROUTES {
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
        let (status, _) = call(&app, method, &path, Some(&token), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}

#[gripsou_core::testkit::db_test]
async fn provider_dto_never_carries_a_secret(pool: PgPool) {
    let dto = provider_dto(
        &pool,
        "powens",
        &[("client_id", "id-1"), ("client_secret", "hunter2")],
    )
    .await;
    let json = dto.to_string();
    assert!(!json.contains("hunter2"), "{json}");
    assert!(json.contains(r#""value":"id-1""#), "{json}");
}

#[gripsou_core::testkit::db_test]
async fn a_bank_provider_is_ready_without_its_webhook_secret(pool: PgPool) {
    let partial = provider_dto(
        &pool,
        "powens",
        &[("client_id", "id"), ("domain", "x.biapi.pro")],
    )
    .await;
    assert_eq!(
        (&partial["ready"], &partial["inUse"]),
        (&json!(false), &json!(false))
    );
    let dto = provider_dto(
        &pool,
        "powens",
        &[
            ("client_id", "id"),
            ("domain", "x.biapi.pro"),
            ("client_secret", "s"),
        ],
    )
    .await;
    assert_eq!(dto["kind"], kind(ProviderKind::Bank));
    assert_eq!((&dto["ready"], &dto["inUse"]), (&json!(true), &json!(true)));
    assert_eq!(
        dto["returnAddress"],
        "https://g.example/connections/callback"
    );
}

#[gripsou_core::testkit::db_test]
async fn a_provider_without_fields_is_in_use_by_default(pool: PgPool) {
    let yahoo = provider_dto(&pool, "yahoo", &[]).await;
    assert_eq!(yahoo["kind"], kind(ProviderKind::Prices));
    assert_eq!(
        (&yahoo["enabled"], &yahoo["ready"], &yahoo["inUse"]),
        (&json!(true), &json!(true), &json!(true))
    );
    assert_eq!(yahoo["returnAddress"], Value::Null);
}

#[gripsou_core::testkit::db_test]
async fn logos_need_the_brandfetch_client_id(pool: PgPool) {
    let none = provider_dto(&pool, "brandfetch", &[]).await;
    assert_eq!(none["kind"], kind(ProviderKind::Logos));
    assert_eq!(
        (&none["enabled"], &none["ready"]),
        (&json!(true), &json!(false))
    );
    let set = provider_dto(&pool, "brandfetch", &[("client_id", "c")]).await;
    assert_eq!(set["inUse"], true);
}

#[gripsou_core::testkit::db_test]
async fn a_categoriser_starts_off(pool: PgPool) {
    let jev = provider_dto(&pool, "jev", &[("api_key", "k")]).await;
    assert_eq!(jev["kind"], kind(ProviderKind::Categorize));
    assert_eq!(
        (&jev["ready"], &jev["enabled"], &jev["inUse"]),
        (&json!(true), &json!(false), &json!(false))
    );
}

#[gripsou_core::testkit::db_test]
async fn saving_the_last_bank_key_answers_ready(pool: PgPool) {
    let jobs = deps();
    let admin = Admin::seed_with(&pool, "a@t.local", jobs.clone()).await;
    for (field, value) in [
        ("client_id", "id"),
        ("domain", "x.biapi.pro"),
        ("client_secret", "s"),
    ] {
        let (status, dto) = admin.set_field("powens", field, value).await;
        assert_eq!(status, StatusCode::OK, "{field}");
        assert_eq!(dto["ready"], field == "client_secret", "{field}");
    }
    assert!(jobs.providers().account("powens").is_some(), "applied live");
}

#[gripsou_core::testkit::db_test]
async fn a_field_is_trimmed_removed_by_a_blank_and_refused_when_unknown(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let stored = || async {
        gripsou_core::repo::provider_config::load(&pool, &gripsou_core::testkit::encryption_key())
            .await
            .unwrap()
            .config
            .get("jev", "api_key")
            .map(str::to_string)
    };
    assert_eq!(
        admin.set_field("jev", "api_key", "  k  ").await.0,
        StatusCode::OK
    );
    assert_eq!(stored().await.as_deref(), Some("k"));
    assert_eq!(
        admin.set_field("jev", "api_key", "   ").await.0,
        StatusCode::OK
    );
    assert_eq!(stored().await, None, "blank removes");
    for (p, f) in [("nope", "api_key"), ("jev", "nope"), ("yahoo", "api_key")] {
        let (status, _) = admin.set_field(p, f, "x").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{p}.{f}");
    }
    let (status, _) = admin.set_field("jev", "api_key", &"x".repeat(1001)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn any_provider_switches_idempotently_and_live(pool: PgPool) {
    let jobs = deps();
    let admin = Admin::seed_with(&pool, "admin@t.local", jobs.clone()).await;
    for key in ["powens", "yahoo", "boursorama", "brandfetch"] {
        for _ in 0..2 {
            let (status, list) = admin.switch(key, false).await;
            assert_eq!(status, StatusCode::OK, "{key}");
            assert!(!enabled(&list, key), "{key}");
        }
    }
    assert!(jobs.providers().prices().is_empty(), "applied live");
    let saved = gripsou_core::repo::settings::provider_switches(&pool)
        .await
        .unwrap();
    assert!(!saved.is_on("yahoo", ProviderKind::Prices), "saved");

    let (_, list) = admin.switch("yahoo", true).await;
    assert!(enabled(&list, "yahoo"));
    assert_eq!(jobs.providers().prices().len(), 1);
}

#[gripsou_core::testkit::db_test]
async fn switching_a_categoriser_on_and_off(pool: PgPool) {
    let admin = Admin::seed(&pool, "admin@t.local").await;
    assert!(enabled(&admin.switch("jev", true).await.1, "jev"));
    assert!(!enabled(&admin.switch("jev", false).await.1, "jev"));
}

#[gripsou_core::testkit::db_test]
async fn set_provider_unknown_key_is_404(pool: PgPool) {
    let admin = Admin::seed(&pool, "admin@t.local").await;
    assert_eq!(admin.switch("nope", true).await.0, StatusCode::NOT_FOUND);
}

#[gripsou_core::testkit::db_test]
async fn create_invite_writes_invite_row(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let (status, resp) = admin.send("POST", "/invites", None).await;
    assert_eq!(status, StatusCode::CREATED);
    let token = resp["token"].as_str().unwrap();
    assert!(!token.is_empty());

    let (kind, target): (String, Option<Uuid>) =
        sqlx::query_as("select type, user_id from invite_token where created_by = $1")
            .bind(admin.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kind, "invite");
    assert_eq!(target, None);

    let stored_token: String =
        sqlx::query_scalar("select token from invite_token where created_by = $1")
            .bind(admin.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_ne!(stored_token, token, "raw token must not be stored");
}

#[gripsou_core::testkit::db_test]
async fn create_reset_link_stores_target_user(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let target = seed_user(&pool, "target@t.local").await;

    let reauth = admin.reauth().await;
    let (status, resp) = admin.reset_link(target, &reauth).await;
    assert_eq!(status, StatusCode::CREATED);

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
    assert_ne!(
        stored_token,
        resp["token"].as_str().unwrap(),
        "raw token must not be stored"
    );
}

#[gripsou_core::testkit::db_test]
async fn create_reset_link_needs_a_reauth_and_another_user(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let target = seed_user(&pool, "target@t.local").await;

    assert_eq!(
        admin.reset_link(target, "forged").await.0,
        StatusCode::FORBIDDEN
    );
    let reauth = admin.reauth().await;
    assert_eq!(
        admin.reset_link(admin.id, &reauth).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        admin.reset_link(target, &reauth).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        admin.reset_link(target, &reauth).await.0,
        StatusCode::FORBIDDEN
    );
}

#[gripsou_core::testkit::db_test]
async fn delete_user_rejects_mismatched_email(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let target = seed_user(&pool, "target@t.local").await;
    assert_eq!(
        admin.delete_user(target, "wrong@t.local").await,
        StatusCode::BAD_REQUEST
    );
    assert!(profile(&pool, target).await.is_some());
}

#[gripsou_core::testkit::db_test]
async fn set_role_promotes_and_demotes_another_user(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let target = seed_user(&pool, "b@t.local").await;

    assert_eq!(
        admin.set_role(target, "admin").await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(profile(&pool, target).await.unwrap().role, Role::Admin);
    assert_eq!(admin.set_role(target, "user").await, StatusCode::NO_CONTENT);
    assert_eq!(profile(&pool, target).await.unwrap().role, Role::User);
}

#[gripsou_core::testkit::db_test]
async fn set_role_refuses_your_own(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    seed_admin(&pool, "b@t.local").await;
    assert_eq!(admin.set_role(admin.id, "user").await, StatusCode::CONFLICT);
}

#[gripsou_core::testkit::db_test]
async fn delete_user_refuses_last_admin(pool: PgPool) {
    let admin = Admin::seed(&pool, "boss@t.local").await;
    assert_eq!(
        admin.delete_user(admin.id, "boss@t.local").await,
        StatusCode::CONFLICT
    );
}

#[gripsou_core::testkit::db_test]
async fn delete_user_removes_target(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let target = seed_user(&pool, "target@t.local").await;
    assert_eq!(
        admin.delete_user(target, "TARGET@t.local").await,
        StatusCode::NO_CONTENT
    );
    assert!(profile(&pool, target).await.is_none());
}

#[gripsou_core::testkit::db_test]
async fn budget_ai_models_rejects_unknown_provider(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let (status, _) = admin
        .send("GET", "/settings/budget-ai/models/nope", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[gripsou_core::testkit::db_test]
async fn budget_ai_settings_name_the_categoriser_in_use(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let (status, off) = admin.send("GET", "/settings/budget-ai", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&off["provider"], &off["defaultModel"]),
        (&Value::Null, &Value::Null)
    );

    assert_eq!(
        admin.set_field("jev", "api_key", "k").await.0,
        StatusCode::OK
    );
    assert_eq!(admin.switch("jev", true).await.0, StatusCode::OK);
    let (_, on) = admin.send("GET", "/settings/budget-ai", None).await;
    assert_eq!(on["provider"], "jev");
    assert_eq!(on["defaultModel"], "jev-latest");
}

#[gripsou_core::testkit::db_test]
async fn the_ai_model_is_trimmed_and_a_blank_clears_it(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    let set = |model: &'static str| {
        admin.send(
            "PATCH",
            "/settings/budget-ai",
            Some(json!({ "model": model })),
        )
    };
    assert_eq!(set(" some-model ").await.0, StatusCode::NO_CONTENT);
    let model = || gripsou_core::repo::settings::budget_ai_model(&pool);
    assert_eq!(model().await.unwrap().as_deref(), Some("some-model"));
    assert_eq!(set("  ").await.0, StatusCode::NO_CONTENT);
    assert_eq!(model().await.unwrap(), None);
}

#[gripsou_core::testkit::db_test]
async fn prices_then_usage(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    for (tin, tout, complete) in [(9_495_459_i64, 4_484_808_i64, true), (0, 0, false)] {
        sqlx::query(
            "insert into budget_ai_run \
             (user_id, model, tokens_in, tokens_out, usage_complete, outcome) \
             values ($1, 'jev:jev-latest', $2, $3, $4, 'ok')",
        )
        .bind(admin.id)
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
    .bind(admin.id)
    .execute(&pool)
    .await
    .unwrap();

    let status = admin
        .set_prices(json!({
            "jev:jev-latest": { "in": "0.042", "out": "0" },
            "unused:m": { "in": "1", "out": "1" },
        }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, v) = admin.send("GET", "/settings/budget-ai/usage", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        v,
        json!({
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
    let admin = Admin::seed(&pool, "a@t.local").await;
    let (status, v) = admin.send("GET", "/settings/budget-ai/usage", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        v,
        json!({"currency": "USD", "models": [], "totalCost": "0"})
    );
}

#[gripsou_core::testkit::db_test]
async fn bad_prices_are_a_400_and_change_nothing(pool: PgPool) {
    let admin = Admin::seed(&pool, "a@t.local").await;
    for (i, o) in [
        ("-1", "0"),
        ("0", "-0.1"),
        ("abc", "0"),
        ("", "0"),
        ("0", "1e3x"),
    ] {
        let status = admin
            .set_prices(json!({ "m:x": { "in": i, "out": o } }))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{i} / {o}");
    }
    assert!(
        gripsou_core::repo::settings::budget_ai_prices(&pool)
            .await
            .unwrap()
            .is_empty()
    );
}
