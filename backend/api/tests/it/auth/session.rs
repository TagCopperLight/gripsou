use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use gripsou_api::auth::{self, AuthUser};
use gripsou_core::repo::session;
use gripsou_core::testkit::seed_user;
use sqlx::PgPool;
use uuid::Uuid;

fn make_parts(bearer: Option<&str>) -> Parts {
    let mut builder = Request::builder();
    if let Some(token) = bearer {
        builder = builder.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    let (parts, _body) = builder.body(()).unwrap().into_parts();
    parts
}

async fn seed_session(pool: &PgPool, user_id: Uuid) -> (String, session::Session) {
    let raw = auth::generate_token();
    let s = session::create(pool, user_id, &auth::hash_token(&raw), None, None, false)
        .await
        .unwrap();
    (raw, s)
}

#[gripsou_core::testkit::db_test]
async fn extractor_accepts_valid_token(pool: PgPool) {
    let user_id = seed_user(&pool).await;
    let (raw, session) = seed_session(&pool, user_id).await;

    let mut parts = make_parts(Some(&raw));
    let auth_user = AuthUser::from_request_parts(&mut parts, &pool)
        .await
        .expect("should succeed for a valid token");

    assert_eq!(auth_user.user_id, user_id);
    assert_eq!(auth_user.session_id, session.id);
}

#[gripsou_core::testkit::db_test]
async fn extractor_rejects_missing_header(pool: PgPool) {
    let mut parts = make_parts(None);
    let err = AuthUser::from_request_parts(&mut parts, &pool)
        .await
        .expect_err("should fail with no Authorization header");
    assert_eq!(err.status(), StatusCode::UNAUTHORIZED);
}

#[gripsou_core::testkit::db_test]
async fn extractor_rejects_garbage_token(pool: PgPool) {
    let mut parts = make_parts(Some("not-a-real-token-xyzzy"));
    let err = AuthUser::from_request_parts(&mut parts, &pool)
        .await
        .expect_err("should fail for unknown token");
    assert_eq!(err.status(), StatusCode::UNAUTHORIZED);
}

#[gripsou_core::testkit::db_test]
async fn extractor_rejects_expired_token(pool: PgPool) {
    let user_id = seed_user(&pool).await;
    let (raw, session) = seed_session(&pool, user_id).await;
    gripsou_core::testkit::expire(&pool, "session", "id = $1", session.id).await;

    let mut parts = make_parts(Some(&raw));
    let err = AuthUser::from_request_parts(&mut parts, &pool)
        .await
        .expect_err("should fail for expired session");
    assert_eq!(err.status(), StatusCode::UNAUTHORIZED);
}

#[gripsou_core::testkit::db_test]
async fn session_lookup_failure_is_a_server_error(pool: PgPool) {
    pool.close().await;
    let mut parts = make_parts(Some("whatever"));
    let err = AuthUser::from_request_parts(&mut parts, &pool)
        .await
        .unwrap_err();
    assert_eq!(err.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
