use crate::kit::*;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use gripsou_api::auth::account::{finish_welcome, me};
use gripsou_api::auth::invite::{mint, redeem_invite, redeem_reset, token_info};
use gripsou_api::auth::{self, dto};
use gripsou_api::error::{ApiError, Json};
use gripsou_core::repo::invite_token::{self, TokenKind};
use sqlx::PgPool;
use uuid::Uuid;

async fn invite(pool: &PgPool, admin: Uuid) -> String {
    mint(pool, TokenKind::Invite, None, admin).await.unwrap()
}

async fn redeem(
    pool: &PgPool,
    token: &str,
    email: &str,
    password: &str,
) -> Result<Json<dto::LoginResponse>, ApiError> {
    redeem_invite(
        State(pool.clone()),
        local(),
        Path(token.to_string()),
        Json(dto::RedeemInviteReq {
            email: email.into(),
            name: "New".into(),
            password: password.into(),
        }),
    )
    .await
}

async fn still_valid(pool: &PgPool, token: &str) -> bool {
    invite_token::find_valid(pool, &auth::hash_token_str(token))
        .await
        .unwrap()
        .is_some()
}

#[gripsou_core::testkit::db_test]
async fn redeem_invite_endpoint_creates_account(pool: PgPool) {
    let admin = seed_admin(&pool, "a@t.local").await;
    let raw = invite(&pool, admin).await;

    let resp = redeem(&pool, &raw, "new@t.local", "hunter2-long")
        .await
        .expect("redeem ok");
    assert!(!resp.0.token.is_empty());
    assert_eq!(resp.0.user.email, "new@t.local");
    assert_eq!(resp.0.user.role, Role::User);
    assert!(!still_valid(&pool, &raw).await);
}

#[gripsou_core::testkit::db_test]
async fn redeemed_account_needs_welcome_until_finished(pool: PgPool) {
    let admin = seed_admin(&pool, "a@t.local").await;
    let raw = invite(&pool, admin).await;
    let resp = redeem(&pool, &raw, "new@t.local", "hunter2-long")
        .await
        .expect("redeem ok");
    assert!(!resp.0.user.welcome_done);

    let session =
        gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&resp.0.token))
            .await
            .unwrap()
            .unwrap();
    let principal = || auth::AuthUser {
        user_id: session.user_id,
        session_id: session.id,
    };
    let status = finish_welcome(State(pool.clone()), principal())
        .await
        .expect("finish ok");
    assert_eq!(status, StatusCode::NO_CONTENT);

    let me_resp = me(State(pool.clone()), principal()).await.expect("me ok");
    assert!(me_resp.0.welcome_done);
}

#[gripsou_core::testkit::db_test]
async fn redeem_invite_endpoint_conflicts_on_existing_email(pool: PgPool) {
    let admin = seed_admin(&pool, "a@t.local").await;
    let raw = invite(&pool, admin).await;

    let err = redeem(&pool, &raw, "a@t.local", "hunter2-long")
        .await
        .unwrap_err();
    assert_eq!(err.status(), StatusCode::CONFLICT);
    assert!(still_valid(&pool, &raw).await);
}

#[gripsou_core::testkit::db_test]
async fn token_info_404_for_unknown(pool: PgPool) {
    let err = token_info(State(pool.clone()), Path("does-not-exist".to_string()))
        .await
        .unwrap_err();
    assert_eq!(err.status(), StatusCode::NOT_FOUND);
}

async fn mint_reset(pool: &PgPool, user: Uuid) -> String {
    let issuer = format!("issuer-{}@t.local", Uuid::new_v4());
    let admin = seed_user_with_password(pool, &issuer, PASSWORD, Role::Admin).await;
    mint(pool, TokenKind::Reset, Some(user), admin)
        .await
        .unwrap()
}

async fn call_redeem_reset(
    pool: &PgPool,
    raw: &str,
    password: &str,
) -> Result<Json<dto::LoginResponse>, ApiError> {
    redeem_reset(
        State(pool.clone()),
        local(),
        Path(raw.to_string()),
        Json(dto::RedeemResetReq {
            password: password.into(),
        }),
    )
    .await
}

#[gripsou_core::testkit::db_test]
async fn redeem_reset_sets_password_and_revokes_sessions(pool: PgPool) {
    let user = seed_user_with_password(&pool, "t@t.local", "old-pw", Role::User).await;
    let old_session = principal_for(&pool, "t@t.local", "old-pw").await;
    let raw = mint_reset(&pool, user).await;

    let resp = call_redeem_reset(&pool, &raw, "new-password")
        .await
        .expect("redeem ok")
        .0;
    assert_eq!(resp.user.email, "t@t.local");
    assert!(
        gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&resp.token))
            .await
            .unwrap()
            .is_some(),
        "the response logs the user in"
    );
    assert!(can_login(&pool, "t@t.local", "new-password").await);
    assert!(!can_login(&pool, "t@t.local", "old-pw").await);
    assert!(!session_alive(&pool, old_session.session_id).await);
}

#[gripsou_core::testkit::db_test]
async fn redeem_reset_token_is_single_use(pool: PgPool) {
    let user = seed_user_with_password(&pool, "t@t.local", "old-pw", Role::User).await;
    let raw = mint_reset(&pool, user).await;
    assert!(
        call_redeem_reset(&pool, &raw, "first-pw").await.is_ok(),
        "first redeem ok"
    );

    let err = call_redeem_reset(&pool, &raw, "second-pw")
        .await
        .expect_err("replay must fail");
    assert_eq!(err.status(), StatusCode::NOT_FOUND);
    assert!(can_login(&pool, "t@t.local", "first-pw").await);
    assert!(!can_login(&pool, "t@t.local", "second-pw").await);
}

#[gripsou_core::testkit::db_test]
async fn redeem_reset_unknown_token_is_404(pool: PgPool) {
    seed_user_with_password(&pool, "t@t.local", "old-pw", Role::User).await;
    let err = call_redeem_reset(&pool, "never-minted", "new-password")
        .await
        .expect_err("unknown token must fail");
    assert_eq!(err.status(), StatusCode::NOT_FOUND);
    assert!(can_login(&pool, "t@t.local", "old-pw").await);
}

#[gripsou_core::testkit::db_test]
async fn redeem_reset_expired_token_is_404(pool: PgPool) {
    let user = seed_user_with_password(&pool, "t@t.local", "old-pw", Role::User).await;
    let raw = mint_reset(&pool, user).await;
    gripsou_core::testkit::expire(
        &pool,
        "invite_token",
        "token = $1",
        auth::hash_token_str(&raw),
    )
    .await;

    let err = call_redeem_reset(&pool, &raw, "new-password")
        .await
        .expect_err("expired token must fail");
    assert_eq!(err.status(), StatusCode::NOT_FOUND);
    assert!(can_login(&pool, "t@t.local", "old-pw").await);
}

#[gripsou_core::testkit::db_test]
async fn reset_refuses_a_short_password(pool: PgPool) {
    let user = seed_user_with_password(&pool, "t@t.local", "old-password", Role::User).await;
    let raw = mint_reset(&pool, user).await;
    let err = call_redeem_reset(&pool, &raw, "1234567").await.unwrap_err();
    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    assert!(call_redeem_reset(&pool, &raw, "12345678").await.is_ok());
}

#[gripsou_core::testkit::db_test]
async fn invite_refuses_a_short_password(pool: PgPool) {
    let admin = seed_admin(&pool, "a@t.local").await;
    let raw = invite(&pool, admin).await;
    let err = redeem(&pool, &raw, "new@t.local", "1234567")
        .await
        .unwrap_err();
    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn redeem_reset_rejects_empty_password(pool: PgPool) {
    let user = seed_user_with_password(&pool, "t@t.local", "old-pw", Role::User).await;
    let raw = mint_reset(&pool, user).await;

    let err = call_redeem_reset(&pool, &raw, "")
        .await
        .expect_err("empty password must fail");
    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    assert!(can_login(&pool, "t@t.local", "old-pw").await);
    assert!(still_valid(&pool, &raw).await);
}
