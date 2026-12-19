use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::StatusCode;
use gripsou_core::provider::{AccountProvider, CompleteConnect, ConnectInit, ProviderError};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::kit::{self, app_with, call, seed_user, session_token};

#[derive(Default)]
struct FakeBank(AtomicUsize);

#[async_trait::async_trait]
impl AccountProvider for FakeBank {
    async fn connect(&self) -> Result<ConnectInit, ProviderError> {
        Ok(ConnectInit {
            redirect_url: Some("https://webview.powens.com/en/connect?x=1".into()),
        })
    }
    async fn complete_connect(
        &self,
        params: &HashMap<String, String>,
    ) -> Result<CompleteConnect, ProviderError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(CompleteConnect {
            credentials: json!({}),
            provider_meta: json!(params),
        })
    }
    async fn sync(&self, _: &Value) -> Result<gripsou_core::dto::SyncResult, ProviderError> {
        Err(ProviderError::NotImplemented)
    }
}

#[gripsou_core::testkit::db_test]
async fn manage_connection_checks_ownership_before_provider_access(pool: PgPool) {
    let owner = seed_user(&pool, "owner@t.local").await;
    let other = seed_user(&pool, "other@t.local").await;
    let id = gripsou_core::repo::connection::insert_pending(&pool, owner, "powens", "Bank")
        .await
        .unwrap();
    let app = kit::app(&pool);
    let token = session_token(&pool, other).await;
    for target in [id, Uuid::new_v4()] {
        let (status, _) = call(
            &app,
            "POST",
            &format!("/api/connections/{target}/manage"),
            Some(&token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let stored = gripsou_core::repo::connection::connection_for_sync(&pool, owner, id)
        .await
        .unwrap();
    assert!(
        stored.is_some(),
        "Manage must not delete the existing connection"
    );
}

#[gripsou_core::testkit::db_test]
async fn sync_connection_is_404_unknown_and_409_busy(pool: PgPool) {
    let user = seed_user(&pool, "a@t.local").await;
    let conn = insert_connection(&pool, user, "c").await;
    let app = kit::app(&pool);
    let token = session_token(&pool, user).await;

    let (nf, _) = call(
        &app,
        "POST",
        &format!("/api/connections/{}/sync", Uuid::new_v4()),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(nf, StatusCode::NOT_FOUND);

    sqlx::query("update connection set status='syncing' where id=$1")
        .bind(conn)
        .execute(&pool)
        .await
        .unwrap();
    let (busy, _) = call(
        &app,
        "POST",
        &format!("/api/connections/{conn}/sync"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(busy, StatusCode::CONFLICT);
}

#[gripsou_core::testkit::db_test]
async fn connections_returns_provider_tree(pool: PgPool) {
    let user = seed_user(&pool, "a@t.local").await;
    let conn = insert_connection(&pool, user, "My bank").await;
    sqlx::query(
        "insert into account (connection_id, name, currency, type_key, color) \
         values ($1,'Checking','EUR','checking','#4dd0b1')",
    )
    .bind(conn)
    .execute(&pool)
    .await
    .unwrap();

    let token = session_token(&pool, user).await;
    let (status, groups) = call(
        &kit::app(&pool),
        "GET",
        "/api/connections",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let groups = groups.as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["providerName"], "Powens");
    let connections = groups[0]["connections"].as_array().unwrap();
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0]["displayName"], "My bank");
    let accounts = connections[0]["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0]["value"], "0");
}

#[gripsou_core::testkit::db_test]
async fn enabled_providers_returns_only_enabled(pool: PgPool) {
    let user = seed_user(&pool, "u@t.local").await;
    let deps = kit::deps();
    let app = app_with(&pool, deps.clone(), gripsou_api::setup::Setup::closed());
    let token = session_token(&pool, user).await;
    let listed = || async {
        let (status, body) = call(&app, "GET", "/api/providers/enabled", Some(&token), None).await;
        assert_eq!(status, StatusCode::OK);
        body.as_array()
            .unwrap()
            .iter()
            .map(|p| p["key"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };

    assert!(listed().await.is_empty(), "not set up");
    let mut c = gripsou_core::provider_config::ProviderConfig::default();
    for (f, v) in [
        ("client_id", "id"),
        ("domain", "x.biapi.pro"),
        ("client_secret", "s"),
    ] {
        c.set("powens", f, Some(v.into()));
    }
    deps.apply_config(c);
    assert_eq!(listed().await, ["powens"]);
    let mut off = gripsou_core::provider_config::Switches::default();
    off.set("powens", false);
    deps.apply_switches(off);
    assert!(listed().await.is_empty(), "switched off");
}

#[gripsou_core::testkit::db_test]
async fn init_connection_rejects_unknown_provider(pool: PgPool) {
    let user = seed_user(&pool, "u@t.local").await;
    let token = session_token(&pool, user).await;
    let (status, _) = call(
        &kit::app(&pool),
        "POST",
        "/api/connections/init",
        Some(&token),
        Some(json!({ "providerKey": "nope" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn init_connection_returns_redirect_url(pool: PgPool) {
    let user = seed_user(&pool, "u@t.local").await;
    let app = app_with_bank(&pool, Arc::new(FakeBank::default()));
    let token = session_token(&pool, user).await;
    let (status, body) = call(
        &app,
        "POST",
        "/api/connections/init",
        Some(&token),
        Some(json!({ "providerKey": "powens" })),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED);
    assert!(
        body["redirectUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://webview.powens.com/en/connect")
    );
}

#[gripsou_core::testkit::db_test]
async fn delete_connection_guards_ownership(pool: PgPool) {
    let owner = seed_user(&pool, "owner@t.local").await;
    let other = seed_user(&pool, "other@t.local").await;
    let conn_id = insert_connection(&pool, owner, "c").await;
    let app = kit::app(&pool);
    let path = format!("/api/connections/{conn_id}");

    let other_token = session_token(&pool, other).await;
    let (status, _) = call(&app, "DELETE", &path, Some(&other_token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let owner_token = session_token(&pool, owner).await;
    let (status, _) = call(&app, "DELETE", &path, Some(&owner_token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let count: i64 = sqlx::query_scalar("select count(*) from connection where id=$1")
        .bind(conn_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[gripsou_core::testkit::db_test]
async fn complete_connection_unknown_id_is_not_found(pool: PgPool) {
    let user = seed_user(&pool, "u@t.local").await;
    let token = session_token(&pool, user).await;
    let (status, body) = complete(&kit::app(&pool), &token, Uuid::new_v4(), json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, "connection not found");
}

#[gripsou_core::testkit::db_test]
async fn a_failed_complete_deletes_the_pending_connection_only(pool: PgPool) {
    use gripsou_core::repo::connection;
    let user = seed_user(&pool, "u@t.local").await;
    let pending = connection::insert_pending(&pool, user, "powens", "Bank")
        .await
        .unwrap();
    let active = connection::insert_pending(&pool, user, "powens", "Bank")
        .await
        .unwrap();
    mark_ok(&pool, active).await;

    let app = kit::app(&pool);
    let token = session_token(&pool, user).await;
    for id in [pending, active] {
        let (status, _) = complete(&app, &token, id, json!({ "error": "access_denied" })).await;
        assert!(!status.is_success(), "{status}");
    }

    let left: Vec<Uuid> = sqlx::query_scalar("select id from connection where user_id = $1")
        .bind(user)
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, vec![active]);
}

#[gripsou_core::testkit::db_test]
async fn a_replayed_or_foreign_callback_never_reaches_the_provider(pool: PgPool) {
    use gripsou_core::repo::connection;
    let user = seed_user(&pool, "u@t.local").await;
    let other = seed_user(&pool, "other@t.local").await;
    let bank = Arc::new(FakeBank::default());
    let app = app_with_bank(&pool, bank.clone());
    let active = connection::insert_pending(&pool, user, "powens", "Bank")
        .await
        .unwrap();
    mark_ok(&pool, active).await;
    let foreign = connection::insert_pending(&pool, other, "powens", "Bank")
        .await
        .unwrap();

    let token = session_token(&pool, user).await;
    for id in [active, foreign] {
        let (status, body) = complete(&app, &token, id, json!({ "code": "c" })).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body, "connection not found");
    }
    assert_eq!(bank.0.load(Ordering::SeqCst), 0);
}

#[gripsou_core::testkit::db_test]
async fn complete_connection_hands_the_provider_the_params_unchanged(pool: PgPool) {
    let user = seed_user(&pool, "u@t.local").await;
    let app = app_with_bank(&pool, Arc::new(FakeBank::default()));
    let id = gripsou_core::repo::connection::insert_pending(&pool, user, "powens", "Bank")
        .await
        .unwrap();
    let params = json!({ "code": "a&b=c", "connection_id": "7" });
    let token = session_token(&pool, user).await;
    let (status, _) = complete(&app, &token, id, params.clone()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let meta: Value = sqlx::query_scalar("select provider_meta from connection where id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(meta, params);
}

fn app_with_bank(pool: &PgPool, bank: Arc<FakeBank>) -> axum::Router {
    let deps = kit::deps();
    deps.set_accounts([("powens".to_string(), bank as Arc<dyn AccountProvider>)].into());
    app_with(pool, deps, gripsou_api::setup::Setup::closed())
}

async fn complete(
    app: &axum::Router,
    token: &str,
    connection_id: Uuid,
    params: Value,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/api/connections/complete",
        Some(token),
        Some(json!({ "connectionId": connection_id, "params": params })),
    )
    .await
}

async fn insert_connection(pool: &PgPool, user: Uuid, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "insert into connection (id, user_id, provider_key, display_name) \
         values ($1, $2, 'powens', $3)",
    )
    .bind(id)
    .bind(user)
    .bind(name)
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn mark_ok(pool: &PgPool, id: Uuid) {
    sqlx::query("update connection set status = 'ok' where id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}
