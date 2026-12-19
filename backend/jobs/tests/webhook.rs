use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use gripsou_core::dto::SyncResult;
use gripsou_core::provider::{
    AccountProvider, CompleteConnect, ConnectInit, ProviderError, WebhookSignal,
};
use gripsou_core::testkit;
use gripsou_jobs::Deps;
use gripsou_providers::powens::PowensProvider;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use sqlx::PgPool;
use uuid::Uuid;

const WEBHOOK_SECRET: &str = "test-webhook-secret";

fn deps() -> Arc<Deps> {
    let deps = gripsou_jobs::testing::deps();
    let powens = PowensProvider::for_test_with_secret("http://127.0.0.1:1", WEBHOOK_SECRET);
    deps.set_accounts(
        [(
            "powens".to_string(),
            Arc::new(powens) as Arc<dyn AccountProvider>,
        )]
        .into(),
    );
    Arc::new(deps)
}

fn sign(secret: &str, path: &str, date: &str, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("POST.{path}.{date}.{body}").as_bytes());
    STANDARD.encode(mac.finalize().into_bytes())
}

async fn seed_connection(pool: &PgPool, user_id: Uuid, ext_conn_id: &str) -> Uuid {
    let conn_id = Uuid::new_v4();
    let meta = serde_json::json!({ "external_connection_id": ext_conn_id });
    let credentials = gripsou_jobs::credentials::seal(
        &testkit::encryption_key(),
        &serde_json::json!({ "auth_token": "test" }),
    )
    .unwrap();
    sqlx::query(
        "insert into connection \
         (id, user_id, provider_key, display_name, status, credentials, provider_meta) \
         values ($1,$2,'powens','Test bank','ok',$3,$4)",
    )
    .bind(conn_id)
    .bind(user_id)
    .bind(credentials)
    .bind(meta)
    .execute(pool)
    .await
    .unwrap();
    conn_id
}

#[gripsou_core::testkit::db_test]
async fn handle_webhook_valid_claims_connection(pool: PgPool) -> anyhow::Result<()> {
    let user_id = testkit::seed_user(&pool).await;
    let conn_id = seed_connection(&pool, user_id, "99").await;

    let path = "/api/webhooks/powens";
    let date = "2024-01-15T10:00:00.000Z";
    let body = r#"{"connection":{"id":99}}"#;
    let sig = sign(WEBHOOK_SECRET, path, date, body);

    let mut headers = std::collections::HashMap::new();
    headers.insert("bi-signature-date".to_string(), date.to_string());
    headers.insert("bi-signature".to_string(), sig);

    let outcome = gripsou_jobs::handle_webhook(
        pool.clone(),
        &deps(),
        "powens",
        path,
        headers,
        body.as_bytes().to_vec(),
    )
    .await;

    assert!(
        matches!(outcome, gripsou_jobs::WebhookOutcome::Accepted),
        "expected Accepted for valid webhook"
    );

    let status: String = sqlx::query_scalar("select status from connection where id=$1")
        .bind(conn_id)
        .fetch_one(&pool)
        .await?;
    assert!(
        status == "syncing" || status == "error",
        "expected connection to be claimed (syncing or error), got {status}"
    );

    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn handle_webhook_bad_signature_unauthorized(pool: PgPool) -> anyhow::Result<()> {
    let (_g, mut writer) = gripsou_core::logs::capture(100);
    let user_id = testkit::seed_user(&pool).await;
    let conn_id = seed_connection(&pool, user_id, "77").await;

    let path = "/api/webhooks/powens";
    let body = r#"{"connection":{"id":77}}"#;

    let mut headers = std::collections::HashMap::new();
    headers.insert(
        "bi-signature-date".to_string(),
        "2024-01-15T10:00:00.000Z".to_string(),
    );
    headers.insert(
        "bi-signature".to_string(),
        "bm90LXRoZS1yaWdodC1zaWc=".to_string(),
    );

    let outcome = gripsou_jobs::handle_webhook(
        pool.clone(),
        &deps(),
        "powens",
        path,
        headers,
        body.as_bytes().to_vec(),
    )
    .await;

    assert!(
        matches!(outcome, gripsou_jobs::WebhookOutcome::Unauthorized),
        "expected Unauthorized for bad signature"
    );

    writer.flush(&pool).await;
    let f: serde_json::Value =
        sqlx::query_scalar("select fields from log where message = 'webhook rejected'")
            .fetch_one(&pool)
            .await?;
    assert_eq!(f["reason"], "bad_signature");
    assert!(
        f["error"]
            .as_str()
            .unwrap()
            .contains("bad webhook signature")
    );

    let status: String = sqlx::query_scalar("select status from connection where id=$1")
        .bind(conn_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        status, "ok",
        "connection status must be unchanged after bad signature"
    );

    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn handle_webhook_unknown_connection_accepted(pool: PgPool) -> anyhow::Result<()> {
    let path = "/api/webhooks/powens";
    let date = "2024-01-15T10:00:00.000Z";
    let body = r#"{"connection":{"id":9999}}"#;
    let sig = sign(WEBHOOK_SECRET, path, date, body);

    let mut headers = std::collections::HashMap::new();
    headers.insert("bi-signature-date".to_string(), date.to_string());
    headers.insert("bi-signature".to_string(), sig);

    let outcome = gripsou_jobs::handle_webhook(
        pool.clone(),
        &deps(),
        "powens",
        path,
        headers,
        body.as_bytes().to_vec(),
    )
    .await;

    assert!(
        matches!(outcome, gripsou_jobs::WebhookOutcome::Accepted),
        "expected Accepted even when connection is unknown"
    );

    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn handle_webhook_refuses_a_disabled_provider(pool: PgPool) -> anyhow::Result<()> {
    let user_id = testkit::seed_user(&pool).await;
    let conn_id = seed_connection(&pool, user_id, "55").await;
    let deps = gripsou_jobs::testing::deps();
    let mut config = gripsou_core::provider_config::ProviderConfig::default();
    for (f, v) in [
        ("client_id", "id"),
        ("domain", "x.biapi.pro"),
        ("client_secret", "s"),
        ("webhook_secret", WEBHOOK_SECRET),
    ] {
        config.set("powens", f, Some(v.into()));
    }
    let mut off = gripsou_core::provider_config::Switches::default();
    off.set("powens", false);
    deps.apply(config, off);

    let path = "/api/webhooks/powens";
    let date = "2024-01-15T10:00:00.000Z";
    let body = r#"{"connection":{"id":55}}"#;
    let mut headers = std::collections::HashMap::new();
    headers.insert("bi-signature-date".to_string(), date.to_string());
    headers.insert(
        "bi-signature".to_string(),
        sign(WEBHOOK_SECRET, path, date, body),
    );

    let outcome = gripsou_jobs::handle_webhook(
        pool.clone(),
        &Arc::new(deps),
        "powens",
        path,
        headers,
        body.as_bytes().to_vec(),
    )
    .await;
    assert!(matches!(outcome, gripsou_jobs::WebhookOutcome::NotFound));
    let status: String = sqlx::query_scalar("select status from connection where id=$1")
        .bind(conn_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(status, "ok");
    Ok(())
}

/// Its first sync waits for `release`, so a webhook can land while it runs.
struct SlowBank {
    syncs: std::sync::atomic::AtomicUsize,
    started: tokio::sync::Notify,
    release: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl AccountProvider for SlowBank {
    async fn connect(&self) -> Result<ConnectInit, ProviderError> {
        Err(ProviderError::NotImplemented)
    }
    async fn complete_connect(
        &self,
        _: &HashMap<String, String>,
    ) -> Result<CompleteConnect, ProviderError> {
        Err(ProviderError::NotImplemented)
    }
    async fn sync(&self, _: &serde_json::Value) -> Result<SyncResult, ProviderError> {
        let n = self.syncs.fetch_add(1, Ordering::SeqCst);
        self.started.notify_one();
        if n == 0 {
            self.release.notified().await;
        }
        Ok(SyncResult::default())
    }
    fn verify_webhook(
        &self,
        _: &str,
        _: &HashMap<String, String>,
        _: &[u8],
    ) -> Result<Option<WebhookSignal>, ProviderError> {
        Ok(Some(WebhookSignal {
            provider_connection_id: "99".into(),
        }))
    }
}

#[gripsou_core::testkit::db_test]
async fn a_webhook_during_a_sync_runs_one_more_sync_after_it(pool: PgPool) -> anyhow::Result<()> {
    let user_id = testkit::seed_user(&pool).await;
    seed_connection(&pool, user_id, "99").await;
    let bank = Arc::new(SlowBank {
        syncs: Default::default(),
        started: Default::default(),
        release: Default::default(),
    });
    let deps = gripsou_jobs::testing::deps();
    deps.set_accounts(
        [(
            "powens".to_string(),
            bank.clone() as Arc<dyn AccountProvider>,
        )]
        .into(),
    );
    let deps = Arc::new(deps);
    let webhook = || {
        gripsou_jobs::handle_webhook(
            pool.clone(),
            &deps,
            "powens",
            "/api/webhooks/powens",
            HashMap::new(),
            Vec::new(),
        )
    };
    let wait = Duration::from_secs(10);

    webhook().await;
    tokio::time::timeout(wait, bank.started.notified()).await?;
    webhook().await;
    webhook().await;
    assert_eq!(bank.syncs.load(Ordering::SeqCst), 1);

    bank.release.notify_one();
    tokio::time::timeout(wait, bank.started.notified()).await?;
    tokio::time::timeout(wait, async {
        while sqlx::query_scalar::<_, String>("select status from connection where user_id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap()
            != "ok"
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await?;
    assert_eq!(
        bank.syncs.load(Ordering::SeqCst),
        2,
        "two webhooks during a sync book a single resync"
    );
    Ok(())
}
