use std::collections::HashMap;
use std::sync::Arc;

use gripsou_core::db::Db;
use gripsou_core::logs::error_chain;
use gripsou_core::repo::connection;

use crate::Deps;
use crate::sync::sync_for_webhook;

pub enum WebhookOutcome {
    NotFound,
    Unauthorized,
    Accepted,
}

pub async fn handle_webhook(
    db: Db,
    deps: &Arc<Deps>,
    provider: &str,
    path: &str,
    headers: HashMap<String, String>,
    body: Vec<u8>,
) -> WebhookOutcome {
    let Some(adapter) = deps.account(provider) else {
        tracing::warn!(provider, reason = "unknown_provider", "webhook rejected");
        return WebhookOutcome::NotFound;
    };
    let signal = match adapter.verify_webhook(path, &headers, &body) {
        Ok(Some(s)) => s,
        Ok(None) => {
            tracing::info!(provider, outcome = "ignored", "webhook received");
            return WebhookOutcome::Accepted;
        }
        Err(e) => {
            tracing::warn!(
                provider,
                reason = "bad_signature",
                error = %error_chain(&e),
                "webhook rejected"
            );
            return WebhookOutcome::Unauthorized;
        }
    };
    match connection::find_by_external_connection_id(&db, provider, &signal.provider_connection_id)
        .await
    {
        Ok(Some((id, user_id))) => {
            tracing::info!(provider, outcome = "matched", connection_id = %id, "webhook received");
            sync_for_webhook(db.clone(), deps.clone(), user_id, id).await;
        }
        Ok(None) => tracing::warn!(
            provider,
            outcome = "unknown_connection",
            external_connection_id = %signal.provider_connection_id,
            "webhook received"
        ),
        Err(e) => {
            tracing::error!(provider, error = %error_chain(&e), "webhook lookup failed")
        }
    }
    WebhookOutcome::Accepted
}
