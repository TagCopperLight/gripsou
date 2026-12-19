use std::sync::Arc;
use std::time::Duration;

use gripsou_core::provider_config::{ProviderConfig, Switches};
use gripsou_jobs::{
    Categorize, Deps, ai_configured, ai_running, categorize_ready, request_categorize,
};
use sqlx::PgPool;
use uuid::Uuid;

fn deps_with(jev_key: bool, jev_on: bool) -> Arc<Deps> {
    let mut c = ProviderConfig::default();
    if jev_key {
        c.set("jev", "api_key", Some("k".into()));
    }
    let mut switches = Switches::default();
    switches.set("jev", jev_on);
    let deps = gripsou_jobs::testing::deps();
    deps.apply(c, switches);
    Arc::new(deps)
}

fn deps() -> Arc<Deps> {
    Arc::new(gripsou_jobs::testing::deps())
}

async fn seed_user(pool: &PgPool, opted_in: bool) -> Uuid {
    let id = gripsou_core::testkit::seed_user(pool).await;
    sqlx::query("update users set budget_ai_enabled = $2 where id = $1")
        .bind(id)
        .bind(opted_in)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn wait_until_free(user: Uuid) {
    let freed = async {
        while ai_running(user) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), freed)
        .await
        .expect("the slot is freed once the run ends");
}

#[test]
fn closed_when_no_categoriser_is_on() {
    assert!(!ai_configured(&deps_with(true, false)));
}

#[test]
fn closed_when_the_key_is_missing() {
    assert!(!ai_configured(&deps_with(false, true)));
}

#[gripsou_core::testkit::db_test]
async fn open_whatever_model_is_set(pool: PgPool) {
    let user = seed_user(&pool, true).await;
    let d = deps_with(true, true);
    for model in [None, Some("  "), Some("jev-2")] {
        gripsou_core::repo::settings::set_budget_ai_model(&pool, model)
            .await
            .unwrap();
        assert!(categorize_ready(&pool, &d, user).await, "{model:?}");
    }
}

#[gripsou_core::testkit::db_test]
async fn open_only_for_the_users_who_opted_in(pool: PgPool) {
    let opted_in = seed_user(&pool, true).await;
    let other = seed_user(&pool, false).await;
    assert!(
        !categorize_ready(&pool, &deps_with(true, false), opted_in).await,
        "AI off server-wide"
    );
    let d = deps_with(true, true);
    assert!(categorize_ready(&pool, &d, opted_in).await);
    assert!(!categorize_ready(&pool, &d, other).await);
}

#[gripsou_core::testkit::db_test]
async fn requests_during_a_run_coalesce_into_one_more_run(pool: PgPool) {
    let user = Uuid::new_v4();
    assert_eq!(
        request_categorize(pool.clone(), deps(), user),
        Categorize::Started
    );
    for _ in 0..2 {
        assert_eq!(
            request_categorize(pool.clone(), deps(), user),
            Categorize::Booked
        );
    }
    assert!(ai_running(user));
    wait_until_free(user).await;
    assert_eq!(
        request_categorize(pool.clone(), deps(), user),
        Categorize::Started,
        "the next request starts afresh"
    );
    wait_until_free(user).await;
}

#[gripsou_core::testkit::db_test]
async fn run_slots_are_per_user(pool: PgPool) {
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    assert_eq!(
        request_categorize(pool.clone(), deps(), a),
        Categorize::Started
    );
    assert_eq!(
        request_categorize(pool.clone(), deps(), b),
        Categorize::Started,
        "B starts while A runs"
    );
    wait_until_free(a).await;
    wait_until_free(b).await;
}

#[gripsou_core::testkit::db_test]
async fn concurrent_requests_start_a_single_run(pool: PgPool) {
    let user = Uuid::new_v4();
    let runtime = tokio::runtime::Handle::current();
    let barrier = Arc::new(std::sync::Barrier::new(16));
    let handles: Vec<_> = (0..16)
        .map(|_| {
            let (barrier, runtime, pool) = (barrier.clone(), runtime.clone(), pool.clone());
            std::thread::spawn(move || {
                let _entered = runtime.enter();
                barrier.wait();
                request_categorize(pool, deps(), user)
            })
        })
        .collect();
    let started = handles
        .into_iter()
        .map(|h| h.join().unwrap())
        .filter(|c| *c == Categorize::Started)
        .count();
    assert_eq!(started, 1);
    wait_until_free(user).await;
}

#[gripsou_core::testkit::db_test]
async fn a_run_that_cannot_start_frees_the_slot(pool: PgPool) {
    let user = gripsou_core::testkit::seed_user(&pool).await;
    assert_eq!(
        request_categorize(pool.clone(), deps(), user),
        Categorize::Started
    );
    wait_until_free(user).await;
    assert_eq!(
        request_categorize(pool.clone(), deps(), user),
        Categorize::Started,
        "the next request starts a run"
    );
    wait_until_free(user).await;
}

#[gripsou_core::testkit::db_test]
async fn a_run_closes_the_row_an_abandoned_run_left_open(pool: PgPool) {
    let user = gripsou_core::testkit::seed_user(&pool).await;
    gripsou_core::repo::budget::ai::start_run(&pool, user, "mock:m")
        .await
        .unwrap();
    request_categorize(pool.clone(), deps(), user);
    wait_until_free(user).await;

    let run = gripsou_core::repo::budget::ai::last_run(&pool, user)
        .await
        .unwrap()
        .expect("the dead run is reported");
    assert_eq!(
        run.outcome,
        gripsou_core::budget::vocab::AiRunOutcome::Error
    );
}
