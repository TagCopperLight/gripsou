use crate::kit::*;
use axum::http::StatusCode;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

async fn list(pool: &PgPool, user: Uuid, query: &str) -> (StatusCode, Value) {
    call_as(
        pool,
        user,
        "GET",
        &format!("/api/transactions{query}"),
        None,
    )
    .await
}

fn descriptions(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|t| t["description"].as_str().unwrap())
        .collect()
}

#[gripsou_core::testkit::db_test]
async fn empty_ids_param_is_not_an_error(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    for query in ["?categoryIds=", "?tagIds=%20%20%20", ""] {
        let (status, body) = list(&pool, alice.user, query).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        assert_eq!(descriptions(&body), vec!["alice-txn"], "{query}");
    }
}

#[gripsou_core::testkit::db_test]
async fn malformed_id_is_still_a_400(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let valid = Uuid::new_v4();
    for query in [
        "?categoryIds=not-a-uuid".to_string(),
        format!("?tagIds={valid},also-not-a-uuid"),
    ] {
        let (status, _) = list(&pool, alice.user, &query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
}

#[gripsou_core::testkit::db_test]
async fn a_real_id_list_still_parses(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let (status, body) = list(&pool, alice.user, &format!("?categoryIds={a},{b}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, Value::Array(vec![]));
}

#[gripsou_core::testkit::db_test]
async fn empty_bucket_param_is_not_an_error(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    for query in ["?bucket=", ""] {
        let (status, body) = list(&pool, alice.user, query).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        assert_eq!(descriptions(&body), vec!["alice-txn"], "{query}");
    }
}

#[gripsou_core::testkit::db_test]
async fn unrecognised_bucket_is_still_a_400(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let (status, _) = list(&pool, alice.user, "?bucket=bogus").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn transactions_lists_only_own(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    seed_owned(&pool, "bob@t.local", "bob-txn").await;
    let (status, body) = list(&pool, alice.user, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(descriptions(&body), vec!["alice-txn"]);
}

#[gripsou_core::testkit::db_test]
async fn transactions_account_filter_cannot_reach_another_user(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let bob = seed_owned(&pool, "bob@t.local", "bob-txn").await;
    let (status, body) = list(&pool, bob.user, &format!("?accountId={}", alice.account)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, Value::Array(vec![]));
}
