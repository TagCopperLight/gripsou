//! One connection's sync: claiming its lock, running it supervised, and
//! starting it the way its provider refreshes.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use gripsou_core::db::Db;
use gripsou_core::error::CoreError;
use gripsou_core::ingest::IngestSummary;
use gripsou_core::logs::error_chain;
use gripsou_core::provider::{Refresh, RefreshMode};
use gripsou_core::repo::connection::{self, BeginSync};
use tracing::Instrument;
use uuid::Uuid;

use crate::{Deps, credentials};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Daily,
    Manual,
    Webhook,
    WebhookTimeout,
    Initial,
    AlreadyFresh,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::Daily => "daily",
            Trigger::Manual => "manual",
            Trigger::Webhook => "webhook",
            Trigger::WebhookTimeout => "webhook_timeout",
            Trigger::Initial => "initial",
            Trigger::AlreadyFresh => "already_fresh",
        }
    }
}

/// Created where the sync is spawned, so a sync started by a request is a child of its `request` span. `provider` is recorded once read.
fn sync_span(user_id: Uuid, connection_id: Uuid, trigger: Trigger) -> tracing::Span {
    tracing::info_span!(
        "sync",
        sync_id = %Uuid::new_v4(),
        connection_id = %connection_id,
        user_id = %user_id,
        trigger = trigger.as_str(),
        provider = tracing::field::Empty,
    )
}

fn skipped(reason: &'static str, user_id: Uuid, connection_id: Uuid, trigger: Trigger) {
    tracing::info!(
        reason,
        trigger = trigger.as_str(),
        connection_id = %connection_id,
        user_id = %user_id,
        "sync skipped"
    );
}

fn granted(outcome: &BeginSync, user_id: Uuid, connection_id: Uuid, trigger: Trigger) -> bool {
    match outcome {
        BeginSync::Started(_) => return true,
        BeginSync::AlreadySyncing => skipped("already_running", user_id, connection_id, trigger),
        BeginSync::NotFound => skipped("not_found", user_id, connection_id, trigger),
        BeginSync::ProviderOff => skipped("provider_off", user_id, connection_id, trigger),
    }
    false
}

/// Connections a webhook reached while they were syncing. The webhook says the provider holds newer data than that sync may have read, so one more sync runs when it ends.
fn resyncs() -> MutexGuard<'static, HashSet<Uuid>> {
    static RESYNCS: OnceLock<Mutex<HashSet<Uuid>>> = OnceLock::new();
    RESYNCS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Booked before claiming: a sync ending between a refused claim and a later booking would never see it.
pub(crate) async fn sync_for_webhook(db: Db, deps: Arc<Deps>, user_id: Uuid, connection_id: Uuid) {
    resyncs().insert(connection_id);
    match claim(&db, user_id, connection_id, Trigger::Webhook).await {
        Some(claimed) => claimed.start(db, deps),
        None => tracing::info!(connection_id = %connection_id, user_id = %user_id, "resync booked"),
    }
}

/// The only way into a sync, which releases the lock however it ends.
pub(crate) struct Claimed {
    user_id: Uuid,
    connection_id: Uuid,
    trigger: Trigger,
}

pub(crate) async fn claim(
    db: &Db,
    user_id: Uuid,
    connection_id: Uuid,
    trigger: Trigger,
) -> Option<Claimed> {
    let outcome = match connection::begin_sync(db, user_id, connection_id).await {
        Ok(o) => o,
        Err(e) => {
            tracing::error!(
                error = %error_chain(&e),
                connection_id = %connection_id,
                "sync claim failed"
            );
            skipped("read_failed", user_id, connection_id, trigger);
            return None;
        }
    };
    if !granted(&outcome, user_id, connection_id, trigger) {
        return None;
    }
    // This sync reads the provider after any webhook booked so far.
    resyncs().remove(&connection_id);
    Some(Claimed {
        user_id,
        connection_id,
        trigger,
    })
}

impl Claimed {
    /// Runs in a `sync` span that is a child of the current one. The handle says whether the data was ingested.
    pub(crate) fn spawn(self, db: Db, deps: Arc<Deps>) -> tokio::task::JoinHandle<bool> {
        let Claimed {
            user_id,
            connection_id,
            trigger,
        } = self;
        let span = sync_span(user_id, connection_id, trigger);
        tokio::spawn(
            async move {
                let ok = supervise(db.clone(), deps.clone(), connection_id)
                    .instrument(span)
                    .await;
                let booked = resyncs().contains(&connection_id);
                if booked
                    && let Some(again) = claim(&db, user_id, connection_id, Trigger::Webhook).await
                {
                    again.start(db, deps);
                }
                ok
            }
            .in_current_span(),
        )
    }

    pub(crate) fn start(self, db: Db, deps: Arc<Deps>) {
        let user_id = self.user_id;
        let sync = self.spawn(db.clone(), deps.clone());
        tokio::spawn(crate::ai::categorize_after(db, deps, user_id, vec![sync]).in_current_span());
    }
}

struct SyncFailure {
    step: &'static str,
    error: String,
}

fn failure(step: &'static str, error: impl Into<String>) -> SyncFailure {
    SyncFailure {
        step,
        error: error.into(),
    }
}

/// Logs exactly one `sync finished`, a panic or timeout included (`failed_step` is `panic` or `timeout`): the task is stopped and the lock released.
async fn supervise(db: Db, deps: Arc<Deps>, connection_id: Uuid) -> bool {
    let started = std::time::Instant::now();
    let limit = deps.time_limit;
    let task_db = db.clone();
    let task = async move { run_sync_logged(&task_db, connection_id, &deps).await };
    let mut handle = tokio::spawn(task.in_current_span());
    let (step, message, error) = match tokio::time::timeout(limit, &mut handle).await {
        Ok(Ok(ok)) => return ok,
        // The panic payload is in JoinError's Display.
        Ok(Err(e)) => ("panic", "sync crashed", e.to_string()),
        Err(_) => {
            // Dropping the handle would leave the task running.
            handle.abort();
            match handle.await {
                // It finished before the abort landed and already released the lock.
                Ok(ok) => return ok,
                Err(e) if e.is_panic() => ("panic", "sync crashed", e.to_string()),
                Err(_) => {
                    let error = format!("still running after {} minutes", limit.as_secs() / 60);
                    ("timeout", "sync took too long", error)
                }
            }
        }
    };
    if let Err(e) = connection::mark_synced_error(&db, connection_id, message).await {
        tracing::error!(
            error = %error_chain(&e),
            "sync failure not recorded"
        );
    }
    // The sync-history line: keep its shape (jobs/tests/sync_log.rs).
    tracing::error!(
        outcome = "failed",
        failed_step = step,
        error = %error,
        duration_ms = started.elapsed().as_millis() as u64,
        "sync finished"
    );
    false
}

/// Only [`supervise`] calls it.
async fn run_sync_logged(db: &Db, connection_id: Uuid, deps: &Deps) -> bool {
    let started = std::time::Instant::now();
    tracing::info!("sync started");
    match run_sync(db, connection_id, deps).await {
        Ok(s) => {
            // If this write fails, the data is committed but the connection shows a spinner until restart.
            if let Err(e) = connection::mark_synced_ok(db, connection_id).await {
                tracing::error!(
                    error = %error_chain(&e),
                    "sync lock not released"
                );
            }
            // The sync-history line: keep its shape (jobs/tests/sync_log.rs).
            tracing::info!(
                outcome = "ok",
                duration_ms = started.elapsed().as_millis() as u64,
                accounts = s.accounts as u64,
                holdings = s.holdings as u64,
                transactions_inserted = s.transactions_inserted as u64,
                transactions_updated = s.transactions_updated as u64,
                holdings_closed = s.holdings_closed as u64,
                transfers_paired = s.transfers_paired as u64,
                "sync finished"
            );
            true
        }
        Err(f) => {
            if let Err(e) = connection::mark_synced_error(db, connection_id, &f.error).await {
                tracing::error!(
                    error = %error_chain(&e),
                    "sync failure not recorded"
                );
            }
            // The sync-history line: keep its shape (jobs/tests/sync_log.rs).
            tracing::error!(
                outcome = "failed",
                failed_step = f.step,
                error = %f.error,
                duration_ms = started.elapsed().as_millis() as u64,
                "sync finished"
            );
            false
        }
    }
}

async fn run_sync(db: &Db, connection_id: Uuid, deps: &Deps) -> Result<IngestSummary, SyncFailure> {
    let source = connection::sync_source(db, connection_id)
        .await
        .map_err(|e| failure("credentials", error_chain(&e)))?
        .ok_or_else(|| failure("credentials", "connection no longer exists"))?;
    let provider_key = source.provider_key;
    tracing::Span::current().record("provider", provider_key.as_str());
    let credentials =
        credentials::open(&deps.key, &source.credentials).map_err(|e| failure("credentials", e))?;
    let providers = deps.providers();
    let adapter = providers.account(provider_key.as_str()).ok_or_else(|| {
        failure(
            "provider_fetch",
            format!("provider '{provider_key}' is off or not set up"),
        )
    })?;

    let t = std::time::Instant::now();
    let result = adapter
        .sync(&credentials)
        .await
        .map_err(|e| failure("provider_fetch", error_chain(&e)))?;
    tracing::info!(
        accounts = result.accounts.len() as u64,
        holdings = result.holdings.len() as u64,
        transactions = result.transactions.len() as u64,
        accounts_skipped = result.skipped.accounts as u64,
        holdings_skipped = result.skipped.holdings as u64,
        transactions_skipped = result.skipped.transactions as u64,
        duration_ms = t.elapsed().as_millis() as u64,
        "provider fetch finished"
    );
    // Bank websites are listed by hand (`powens/institutions.rs`): this is how a missing bank gets noticed.
    if gripsou_providers::registry::institution_domain(&provider_key, &result.institution.key)
        .is_none()
    {
        tracing::warn!(
            institution_key = %result.institution.key,
            institution_name = %result.institution.name,
            "institution has no logo"
        );
    }

    let t = std::time::Instant::now();
    let s = gripsou_core::ingest::ingest(db, connection_id, &result)
        .await
        .map_err(|e| failure("ingest", error_chain(&e)))?;
    tracing::info!(
        accounts = s.accounts as u64,
        holdings = s.holdings as u64,
        transactions_inserted = s.transactions_inserted as u64,
        transactions_updated = s.transactions_updated as u64,
        transactions_skipped = s.transactions_skipped as u64,
        snapshots = s.snapshots as u64,
        holdings_closed = s.holdings_closed as u64,
        backfill_rows = s.backfill_rows as u64,
        transfers_paired = s.transfers_paired as u64,
        duration_ms = t.elapsed().as_millis() as u64,
        "ingest finished"
    );

    // Best-effort: a failure must not fail the sync.
    let t = std::time::Instant::now();
    match gripsou_core::price_sync::fetch_prices_for_connection(
        db,
        connection_id,
        providers.prices(),
    )
    .await
    {
        Ok(p) => tracing::info!(
            resolved = p.resolved as u64,
            inserted = p.prices_inserted as u64,
            skipped_fresh = p.skipped_fresh as u64,
            unresolved = p.unresolved as u64,
            failed = p.failed as u64,
            skipped_unlabelled = p.skipped_unlabelled as u64,
            duration_ms = t.elapsed().as_millis() as u64,
            "price fetch finished"
        ),
        Err(e) => tracing::warn!(error = %error_chain(&e), "price fetch failed"),
    }
    let t = std::time::Instant::now();
    match gripsou_core::composition_sync::fetch_composition_for_connection(
        db,
        connection_id,
        providers.compositions(),
    )
    .await
    {
        Ok(c) => tracing::info!(
            resolved = c.resolved as u64,
            fetched = c.fetched as u64,
            unresolved = c.unresolved as u64,
            failed = c.failed as u64,
            duration_ms = t.elapsed().as_millis() as u64,
            "composition fetch finished"
        ),
        Err(e) => tracing::warn!(error = %error_chain(&e), "composition fetch failed"),
    }
    Ok(s)
}

/// Webhook providers request a refresh and await the webhook (status 'awaiting'); others fetch directly under `trigger`. Errs only on a database failure.
pub async fn request_sync(
    db: Db,
    deps: &Arc<Deps>,
    user_id: Uuid,
    id: Uuid,
    trigger: Trigger,
) -> Result<BeginSync, CoreError> {
    let Some(conn) = connection::connection_for_sync(&db, user_id, id).await? else {
        skipped("not_found", user_id, id, trigger);
        return Ok(BeginSync::NotFound);
    };

    let Some(adapter) = deps.account(conn.provider_key.as_str()) else {
        skipped("provider_off", user_id, id, trigger);
        return Ok(BeginSync::ProviderOff);
    };
    let webhook = adapter.refresh_mode(&conn.provider_meta) == RefreshMode::Webhook;

    // A webhook provider's lock is `awaiting` until its webhook claims the sync.
    let outcome = if webhook {
        connection::begin_await(&db, user_id, id).await
    } else {
        connection::begin_sync(&db, user_id, id).await
    }?;
    if granted(&outcome, user_id, id, trigger) {
        if webhook {
            tracing::info!(
                connection_id = %id,
                user_id = %user_id,
                trigger = trigger.as_str(),
                "refresh requested"
            );
            tokio::spawn(
                do_request_refresh(db.clone(), deps.clone(), user_id, id, conn).in_current_span(),
            );
        } else {
            let claimed = Claimed {
                user_id,
                connection_id: id,
                trigger,
            };
            claimed.start(db.clone(), deps.clone());
        }
    }
    Ok(outcome)
}

/// Marking the error also releases the awaiting claim.
async fn refresh_failed(db: &Db, id: Uuid, msg: impl Into<String>) {
    let msg = msg.into();
    tracing::error!(connection_id = %id, error = %msg, "refresh request failed");
    if let Err(e) = connection::mark_refresh_failed(db, id, &msg).await {
        tracing::error!(
            connection_id = %id,
            error = %error_chain(&e),
            "refresh failure not recorded"
        );
    }
}

async fn do_request_refresh(
    db: Db,
    deps: Arc<Deps>,
    user_id: Uuid,
    id: Uuid,
    conn: connection::ConnForSync,
) {
    let creds = match credentials::open(&deps.key, &conn.credentials) {
        Ok(c) => c,
        Err(e) => {
            refresh_failed(&db, id, e).await;
            return;
        }
    };
    let Some(adapter) = deps.account(conn.provider_key.as_str()) else {
        refresh_failed(
            &db,
            id,
            format!("no adapter for provider '{}'", conn.provider_key),
        )
        .await;
        return;
    };
    match adapter.request_refresh(&creds, &conn.provider_meta).await {
        // The webhook or the awaiting-timeout reaper drives the fetch.
        Ok(Refresh::Requested) => {}
        // Fetch now. If the provider was refreshing already, its webhook books one more sync.
        Ok(Refresh::AlreadyFresh) => {
            tracing::info!(connection_id = %id, "refresh refused as already up to date");
            if let Some(claimed) = claim(&db, user_id, id, Trigger::AlreadyFresh).await {
                claimed.start(db, deps);
            }
        }
        Err(e) => refresh_failed(&db, id, error_chain(&e)).await,
    }
}
