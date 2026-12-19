use crate::kit::*;
use axum::http::StatusCode;
use gripsou_api::setup::{self, Setup};
use serde_json::{Value, json};
use sqlx::PgPool;

const CODE: &str = "K7QM-3XRD-9PWF";

fn open(pool: &PgPool) -> axum::Router {
    app_with(pool, deps(), Setup::open(CODE))
}

async fn post(app: &axum::Router, code: &str) -> (StatusCode, Value) {
    post_with(app, code, "hunter2-long").await
}

async fn post_with(app: &axum::Router, code: &str, password: &str) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/api/setup",
        None,
        Some(json!({
            "code": code,
            "email": "admin@t.local",
            "name": "Admin",
            "password": password,
        })),
    )
    .await
}

async fn needed(app: &axum::Router) -> bool {
    let (status, body) = call(app, "GET", "/api/setup", None, None).await;
    assert_eq!(status, StatusCode::OK);
    body["needed"].as_bool().unwrap()
}

async fn users(pool: &PgPool) -> i64 {
    sqlx::query_scalar("select count(*) from users")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[gripsou_core::testkit::db_test]
async fn codes_read_forgivingly(pool: PgPool) {
    for (opened, typed) in [(CODE, " k7qm 3xrd-9pwf "), ("0111", "O1L-I")] {
        sqlx::query("delete from users")
            .execute(&pool)
            .await
            .unwrap();
        let app = app_with(&pool, deps(), Setup::open(opened));
        let (status, _) = post(&app, typed).await;
        assert_eq!(status, StatusCode::OK, "{typed}");
    }
}

#[gripsou_core::testkit::db_test]
async fn the_right_code_creates_the_admin_once(pool: PgPool) {
    let app = open(&pool);
    assert!(needed(&app).await);

    let (status, _) = post(&app, "AAAA-BBBB-CCCC").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(users(&pool).await, 0);

    let (status, resp) = post(&app, "k7qm 3xrd 9pwf").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp["user"]["role"], "admin");
    assert_eq!(resp["user"]["welcomeDone"], false);
    let token = resp["token"].as_str().unwrap();
    let (me, _) = call(&app, "GET", "/api/auth/me", Some(token), None).await;
    assert_eq!(me, StatusCode::OK, "the answer signs the admin in");
    assert!(!needed(&app).await);

    let (again, _) = post(&app, CODE).await;
    assert_eq!(again, StatusCode::NOT_FOUND);
    assert_eq!(users(&pool).await, 1);
}

#[gripsou_core::testkit::db_test]
async fn a_user_made_after_startup_closes_setup(pool: PgPool) {
    let app = open(&pool);
    seed_user(&pool, "by-hand@t.local").await;
    assert!(!needed(&app).await);
    let (status, _) = post(&app, CODE).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(users(&pool).await, 1);
}

#[gripsou_core::testkit::db_test]
async fn the_insert_refuses_when_a_user_exists(pool: PgPool) {
    let app = open(&pool);
    seed_user(&pool, "by-hand@t.local").await;
    let (status, _) = post(&app, CODE).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(users(&pool).await, 1);
    assert!(!needed(&app).await);
}

#[gripsou_core::testkit::db_test]
async fn two_requests_at_once_create_one_admin(pool: PgPool) {
    let app = open(&pool);
    let ((a, _), (b, _)) = tokio::join!(post(&app, CODE), post(&app, CODE));
    assert_eq!(a.is_success() as u8 + b.is_success() as u8, 1);
    assert_eq!(users(&pool).await, 1);
}

#[gripsou_core::testkit::db_test]
async fn the_31st_wrong_code_from_one_ip_waits(pool: PgPool) {
    let app = open(&pool);
    for _ in 0..30 {
        let (status, _) = post(&app, "AAAA-BBBB-CCCC").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = post(&app, CODE).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(users(&pool).await, 0);
}

#[gripsou_core::testkit::db_test]
async fn a_bad_password_is_not_a_guess(pool: PgPool) {
    let app = open(&pool);
    let (status, _) = post_with(&app, CODE, "short").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(needed(&app).await);
}

#[gripsou_core::testkit::db_test]
async fn the_code_never_reaches_the_saved_log(pool: PgPool) {
    let (_g, mut writer) = gripsou_core::logs::capture(1000);
    let started = app_with(&pool, deps(), setup::start(&pool).await.unwrap());
    assert!(needed(&started).await);
    let app = open(&pool);
    post(&app, "AAAA-BBBB-CCCC").await;
    let (status, _) = post(&app, CODE).await;
    assert_eq!(status, StatusCode::OK);
    writer.flush(&pool).await;

    let lines: Vec<(String, serde_json::Value)> =
        sqlx::query_as("select message, fields from log order by id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let messages: Vec<&str> = lines.iter().map(|(m, _)| m.as_str()).collect();
    for expected in [
        "setup code printed",
        "setup code refused",
        "first admin created",
    ] {
        assert!(messages.contains(&expected), "{messages:?}");
    }
    let saved = format!("{lines:?}");
    for secret in [CODE, "K7QM3XRD9PWF", "AAAA-BBBB-CCCC", "AAAABBBBCCCC"] {
        assert!(!saved.contains(secret), "{saved}");
    }
    let printed = &lines
        .iter()
        .find(|(m, _)| m == "setup code printed")
        .unwrap()
        .1;
    assert_eq!(printed, &serde_json::json!({}));
}

#[gripsou_core::testkit::db_test]
async fn startup_opens_setup_only_on_an_empty_database(pool: PgPool) {
    let empty = app_with(&pool, deps(), setup::start(&pool).await.unwrap());
    assert!(needed(&empty).await);
    seed_user(&pool, "a@t.local").await;
    let taken = app_with(&pool, deps(), setup::start(&pool).await.unwrap());
    assert!(!needed(&taken).await);
}
