use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use gripsou_core::budget::ai::RunOutcome;
use gripsou_core::db::Db;
use gripsou_providers::registry::{Port, Providers};
use tracing::Instrument;
use uuid::Uuid;

use crate::Deps;

fn server_choice(model: Option<&str>, providers: &Providers) -> Option<(&'static str, String)> {
    let entry = providers.categorizer_entry()?;
    let Port::Categorize { default_model, .. } = entry.port else {
        return None;
    };
    let model = model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(default_model);
    Some((entry.key(), model.to_string()))
}

pub fn ai_configured(deps: &Deps) -> bool {
    deps.providers().categorizer_entry().is_some()
}

async fn open_gate(
    db: &Db,
    providers: &Providers,
    user_id: Uuid,
) -> Option<(&'static str, String)> {
    providers.categorizer_entry()?;
    let model = match gripsou_core::repo::settings::budget_ai_model(db).await {
        Ok(m) => m,
        Err(e) => {
            tracing::error!(error = %gripsou_core::logs::error_chain(&e), "ai settings unreadable");
            return None;
        }
    };
    let choice = server_choice(model.as_deref(), providers)?;
    match gripsou_core::repo::prefs::budget_ai_enabled(db, user_id).await {
        Ok(true) => Some(choice),
        Ok(false) => None,
        Err(e) => {
            tracing::error!(user_id = %user_id, error = %gripsou_core::logs::error_chain(&e), "ai opt-in unreadable");
            None
        }
    }
}

pub async fn categorize_ready(db: &Db, deps: &Deps, user_id: Uuid) -> bool {
    open_gate(db, &deps.providers(), user_id).await.is_some()
}

async fn categorize_user(db: Db, deps: Arc<Deps>, user_id: Uuid) {
    let providers = deps.providers();
    let Some((kind, model)) = open_gate(&db, &providers, user_id).await else {
        return;
    };
    let Some(c) = providers.categorizer(Some(&model)) else {
        tracing::error!(provider = %kind, "ai provider key missing");
        return;
    };
    match gripsou_core::budget::ai::run_for_user(&db, user_id, c.as_ref()).await {
        Ok(RunOutcome::Finished {
            outcome,
            items,
            batches,
        }) => tracing::info!(
            outcome = %outcome,
            items = items as i64,
            batches = batches as i64,
            "ai run finished"
        ),
        Ok(RunOutcome::Nothing) => tracing::debug!("ai run skipped: nothing to categorise"),
        Err(e) => tracing::error!(error = %gripsou_core::logs::error_chain(&e), "ai run failed"),
    }
}

static AI_RUNS: LazyLock<Mutex<HashMap<Uuid, bool>>> = LazyLock::new(Default::default);

fn ai_runs() -> std::sync::MutexGuard<'static, HashMap<Uuid, bool>> {
    AI_RUNS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn ai_running(user_id: Uuid) -> bool {
    ai_runs().contains_key(&user_id)
}

fn claim_run(user_id: Uuid) -> bool {
    let mut runs = ai_runs();
    if let Some(again) = runs.get_mut(&user_id) {
        *again = true;
        return false;
    }
    runs.insert(user_id, false);
    true
}

fn run_again(user_id: Uuid) -> bool {
    let mut runs = ai_runs();
    match runs.get_mut(&user_id) {
        Some(again) if *again => {
            *again = false;
            true
        }
        _ => {
            runs.remove(&user_id);
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Categorize {
    Started,
    Booked,
}

pub fn request_categorize(db: Db, deps: Arc<Deps>, user_id: Uuid) -> Categorize {
    if !claim_run(user_id) {
        return Categorize::Booked;
    }
    tokio::spawn(async move {
        loop {
            guarded(
                &db,
                user_id,
                categorize_user(db.clone(), deps.clone(), user_id),
            )
            .instrument(gripsou_core::budget::ai::run_span(user_id))
            .await;
            if !run_again(user_id) {
                break;
            }
        }
    });
    Categorize::Started
}

pub(crate) async fn categorize_after(
    db: Db,
    deps: Arc<Deps>,
    user_id: Uuid,
    syncs: Vec<tokio::task::JoinHandle<bool>>,
) {
    let mut any_ok = false;
    for s in syncs {
        match s.await {
            Ok(ok) => any_ok |= ok,
            Err(e) => tracing::error!(user_id = %user_id, error = %e, "sync task crashed"),
        }
    }
    if any_ok {
        request_categorize(db, deps, user_id);
    }
}

async fn guarded<F>(db: &Db, user_id: Uuid, run: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Err(e) = tokio::spawn(run.in_current_span()).await {
        tracing::error!(user_id = %user_id, error = %e, "ai run crashed");
    }
    if let Err(e) = gripsou_core::repo::budget::ai::close_abandoned_runs(db, Some(user_id)).await {
        tracing::error!(
            user_id = %user_id,
            error = %gripsou_core::logs::error_chain(&e),
            "ai run not closed"
        );
    }
}
