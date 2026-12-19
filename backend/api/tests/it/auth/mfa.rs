use crate::kit::*;
use axum::extract::State;
use axum::http::StatusCode;
use gripsou_api::auth::challenge::{self, Reauth};
use gripsou_api::auth::mfa::*;
use gripsou_api::auth::throttle::Throttles;
use gripsou_api::auth::{AuthUser, dto, factors};
use gripsou_api::error::{ApiError, Json};
use gripsou_core::repo::mfa as repo;
use gripsou_core::testkit::encryption_key as key;
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

async fn setup(pool: &PgPool, a: &AuthUser) -> Result<Json<dto::TotpSetup>, ApiError> {
    let token = reauth_token(pool, a, "hunter22").await;
    setup_with(pool, a, Some(&token)).await
}

async fn setup_with(
    pool: &PgPool,
    a: &AuthUser,
    token: Option<&str>,
) -> Result<Json<dto::TotpSetup>, ApiError> {
    totp_setup(
        State(pool.clone()),
        State(key()),
        a.clone(),
        Json(dto::FactorSetupReq {
            reauth: token.map(Into::into),
        }),
    )
    .await
}

async fn stored_secret(pool: &PgPool, user_id: Uuid) -> Vec<u8> {
    let row = repo::totp(pool, user_id).await.unwrap().unwrap();
    key().decrypt(&row.secret_enc).unwrap()
}

async fn confirm(
    pool: &PgPool,
    a: &AuthUser,
    code: String,
) -> Result<Json<dto::RecoveryCodes>, ApiError> {
    confirm_with(pool, a, code, &throttles()).await
}

async fn confirm_with(
    pool: &PgPool,
    a: &AuthUser,
    code: String,
    throttles: &Arc<Throttles>,
) -> Result<Json<dto::RecoveryCodes>, ApiError> {
    totp_confirm(
        State(pool.clone()),
        State(key()),
        State(throttles.clone()),
        a.clone(),
        Json(dto::TotpConfirmReq { code }),
    )
    .await
}

async fn reauth_valid(pool: &PgPool, token: &str) -> bool {
    challenge::find::<Reauth>(pool, token)
        .await
        .unwrap()
        .is_some()
}

async fn enrol(pool: &PgPool, a: &AuthUser) -> (Vec<u8>, Vec<String>) {
    let _ = setup(pool, a).await.unwrap();
    let secret = stored_secret(pool, a.user_id).await;
    let codes = confirm(pool, a, totp_now(&secret))
        .await
        .unwrap()
        .0
        .recovery_codes;
    (secret, codes)
}

async fn try_reauth(
    pool: &PgPool,
    throttles: &Arc<Throttles>,
    a: &AuthUser,
    password: &str,
) -> Result<Json<dto::ReauthResponse>, ApiError> {
    reauth(
        State(pool.clone()),
        State(throttles.clone()),
        local(),
        a.clone(),
        Json(dto::ReauthReq {
            password: password.into(),
        }),
    )
    .await
}

async fn remove(pool: &PgPool, a: &AuthUser, token: &str) -> Result<StatusCode, ApiError> {
    totp_remove(
        State(pool.clone()),
        a.clone(),
        Json(dto::ReauthTokenReq {
            reauth: token.into(),
        }),
    )
    .await
}

async fn regenerate(
    pool: &PgPool,
    a: &AuthUser,
    token: &str,
) -> Result<Json<dto::RecoveryCodes>, ApiError> {
    recovery_regenerate(
        State(pool.clone()),
        a.clone(),
        Json(dto::ReauthTokenReq {
            reauth: token.into(),
        }),
    )
    .await
}

#[gripsou_core::testkit::db_test]
async fn setup_then_confirm_enables_totp_and_drops_other_sessions(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let _other = seed_session(&pool, uid).await;
    let setup = setup(&pool, &me).await.unwrap().0;
    assert!(setup.qr_svg.contains("<svg"));
    let secret = stored_secret(&pool, uid).await;
    assert_eq!(setup.secret, factors::base32_secret(&secret));
    let codes = confirm(&pool, &me, totp_now(&secret))
        .await
        .unwrap()
        .0
        .recovery_codes;
    assert_eq!(codes.len(), 10);
    let st = status(State(pool.clone()), me.clone()).await.unwrap().0;
    assert!(st.totp);
    assert_eq!(st.recovery_remaining, 10);
    assert_eq!(sessions(&pool, uid).await, 1);
    let left: Uuid = sqlx::query_scalar("select id from session where user_id = $1")
        .bind(uid)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, me.session_id);
}

#[gripsou_core::testkit::db_test]
async fn a_second_setup_replaces_the_first_secret(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let _ = setup(&pool, &me).await.unwrap();
    let first = stored_secret(&pool, uid).await;
    let _ = setup(&pool, &me).await.unwrap();
    let second = stored_secret(&pool, uid).await;
    assert_ne!(first, second);
    let err = confirm(&pool, &me, totp_now(&first)).await.unwrap_err();
    assert_eq!(err, ApiError::bad_request("invalid code"));
    assert!(confirm(&pool, &me, totp_now(&second)).await.is_ok());
}

#[gripsou_core::testkit::db_test]
async fn setup_needs_no_reauth_until_the_welcome_is_done(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    assert!(setup_with(&pool, &me, None).await.is_ok());
    gripsou_core::repo::user::finish_welcome(&pool, uid)
        .await
        .unwrap();
    assert_eq!(
        setup_with(&pool, &me, None).await.unwrap_err(),
        ApiError::ReauthRequired
    );
}

#[gripsou_core::testkit::db_test]
async fn setup_needs_a_fresh_reauth_of_the_caller(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let other_uid = seed_user(&pool, "b@t.local").await;
    let me = seed_session(&pool, uid).await;
    let other = seed_session(&pool, other_uid).await;
    for bad in ["", "random-token"] {
        let err = setup_with(&pool, &me, Some(bad)).await.unwrap_err();
        assert_eq!(err, ApiError::ReauthRequired);
    }
    let theirs = reauth_token(&pool, &other, "hunter22").await;
    assert_eq!(
        setup_with(&pool, &me, Some(&theirs))
            .await
            .unwrap_err()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert!(repo::totp(&pool, uid).await.unwrap().is_none());
    let tok = reauth_token(&pool, &me, "hunter22").await;
    assert!(setup_with(&pool, &me, Some(&tok)).await.is_ok());
    assert_eq!(
        setup_with(&pool, &me, Some(&tok))
            .await
            .unwrap_err()
            .status(),
        StatusCode::FORBIDDEN
    );
}

#[gripsou_core::testkit::db_test]
async fn removal_with_only_a_pending_setup_is_not_found_and_keeps_sessions(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let _other = seed_session(&pool, uid).await;
    let _ = setup(&pool, &me).await.unwrap();
    let tok = reauth_token(&pool, &me, "hunter22").await;
    assert_eq!(
        remove(&pool, &me, &tok).await.unwrap_err().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(sessions(&pool, uid).await, 2);
    assert!(reauth_valid(&pool, &tok).await);
    assert!(repo::totp(&pool, uid).await.unwrap().is_some());
}

#[gripsou_core::testkit::db_test]
async fn setup_after_confirm_is_a_conflict_and_keeps_the_token(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    enrol(&pool, &me).await;
    let token = reauth_token(&pool, &me, "hunter22").await;
    let err = setup_with(&pool, &me, Some(&token)).await.unwrap_err();
    assert_eq!(err.status(), StatusCode::CONFLICT);
    assert_eq!(err.message(), "authenticator already set up");
    assert!(reauth_valid(&pool, &token).await);
}

#[gripsou_core::testkit::db_test]
async fn wrong_confirm_codes_are_throttled_and_a_right_one_clears(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let throttle = throttles();
    let _ = setup(&pool, &me).await.unwrap();
    let secret = stored_secret(&pool, uid).await;
    for _ in 0..4 {
        let err = confirm_with(&pool, &me, wrong_totp(&secret), &throttle)
            .await
            .unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    }
    let _ = confirm_with(&pool, &me, totp_now(&secret), &throttle)
        .await
        .unwrap();
    for _ in 0..5 {
        let _ = throttle.setup_code(uid, Instant::now()).expect("cleared");
    }
}

#[gripsou_core::testkit::db_test]
async fn the_sixth_confirm_attempt_waits(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let throttle = throttles();
    let _ = setup(&pool, &me).await.unwrap();
    let secret = stored_secret(&pool, uid).await;
    for _ in 0..5 {
        let err = confirm_with(&pool, &me, wrong_totp(&secret), &throttle)
            .await
            .unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    }
    let err = confirm_with(&pool, &me, totp_now(&secret), &throttle)
        .await
        .unwrap_err();
    assert_eq!(err.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(err, ApiError::TooMany { retry_after: 60 });
    assert!(!repo::status(&pool, uid).await.unwrap().totp);
}

#[gripsou_core::testkit::db_test]
async fn an_abandoned_setup_cannot_be_confirmed(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let _ = setup(&pool, &me).await.unwrap();
    let secret = stored_secret(&pool, uid).await;
    sqlx::query(
        "update user_totp set created_at = now() - interval '11 minutes' \
         where user_id = $1",
    )
    .bind(uid)
    .execute(&pool)
    .await
    .unwrap();
    let err = confirm(&pool, &me, totp_now(&secret)).await.unwrap_err();
    assert_eq!(err, ApiError::Conflict("no setup in progress"));
    assert!(!repo::status(&pool, uid).await.unwrap().totp);
}

#[gripsou_core::testkit::db_test]
async fn confirm_with_a_wrong_code_or_no_setup_fails(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let err = confirm(&pool, &me, "123456".into()).await.unwrap_err();
    assert_eq!(err.status(), StatusCode::CONFLICT);
    let _ = setup(&pool, &me).await.unwrap();
    let secret = stored_secret(&pool, uid).await;
    let err = confirm(&pool, &me, wrong_totp(&secret)).await.unwrap_err();
    assert_eq!(err, ApiError::bad_request("invalid code"));
    assert!(!repo::status(&pool, uid).await.unwrap().totp);
}

#[gripsou_core::testkit::db_test]
async fn removal_needs_a_fresh_reauth_of_the_caller(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let other_uid = seed_user(&pool, "b@t.local").await;
    let me = seed_session(&pool, uid).await;
    let other = seed_session(&pool, other_uid).await;
    enrol(&pool, &me).await;
    let _s = seed_session(&pool, uid).await;

    for bad in ["", "random-token"] {
        let err = remove(&pool, &me, bad).await.unwrap_err();
        assert_eq!(err, ApiError::ReauthRequired);
    }
    let theirs = reauth_token(&pool, &other, "hunter22").await;
    assert_eq!(
        remove(&pool, &me, &theirs).await.unwrap_err().status(),
        StatusCode::FORBIDDEN
    );
    assert!(!reauth_valid(&pool, &theirs).await);
    assert!(repo::status(&pool, uid).await.unwrap().totp);

    let fresh = reauth_token(&pool, &me, "hunter22").await;
    assert_eq!(
        remove(&pool, &me, &fresh).await.unwrap(),
        StatusCode::NO_CONTENT
    );
    let st = repo::status(&pool, uid).await.unwrap();
    assert!(!st.totp);
    assert_eq!(st.recovery_remaining, 0);
    assert_eq!(sessions(&pool, uid).await, 1);
    assert!(!reauth_valid(&pool, &fresh).await);
}

#[gripsou_core::testkit::db_test]
async fn removal_without_totp_is_not_found(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let tok = reauth_token(&pool, &me, "hunter22").await;
    assert_eq!(
        remove(&pool, &me, &tok).await.unwrap_err().status(),
        StatusCode::NOT_FOUND
    );
    assert!(reauth_valid(&pool, &tok).await, "a refusal keeps the token");
}

#[gripsou_core::testkit::db_test]
async fn reauth_wrong_password_is_400_and_throttled(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let throttle = throttles();
    for _ in 0..5 {
        let err = try_reauth(&pool, &throttle, &me, "wrong")
            .await
            .unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
        assert_eq!(err.message(), "password is incorrect");
    }
    let err = try_reauth(&pool, &throttle, &me, "hunter22")
        .await
        .unwrap_err();
    assert_eq!(err.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[gripsou_core::testkit::db_test]
async fn regenerate_replaces_the_codes(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let (_, old) = enrol(&pool, &me).await;
    let _s = seed_session(&pool, uid).await;
    let tok = reauth_token(&pool, &me, "hunter22").await;
    let new = regenerate(&pool, &me, &tok).await.unwrap().0.recovery_codes;
    assert_eq!(new.len(), 10);
    assert_eq!(sessions(&pool, uid).await, 1);
    for c in &old {
        assert!(
            repo::use_recovery_code(
                &mut pool.acquire().await.unwrap(),
                uid,
                &factors::hash_recovery_code(c)
            )
            .await
            .unwrap()
            .is_none()
        );
    }
    assert!(
        repo::use_recovery_code(
            &mut pool.acquire().await.unwrap(),
            uid,
            &factors::hash_recovery_code(&new[0])
        )
        .await
        .unwrap()
        .is_some()
    );
    let err = regenerate(&pool, &me, &tok).await.unwrap_err();
    assert_eq!(err.status(), StatusCode::FORBIDDEN);
}

#[gripsou_core::testkit::db_test]
async fn regenerate_needs_a_confirmed_totp(pool: PgPool) {
    let uid = seed_user(&pool, "a@t.local").await;
    let me = seed_session(&pool, uid).await;
    let tok = reauth_token(&pool, &me, "hunter22").await;
    let err = regenerate(&pool, &me, &tok).await.unwrap_err();
    assert_eq!(err.status(), StatusCode::CONFLICT);
    assert!(reauth_valid(&pool, &tok).await, "a refusal keeps the token");
}

#[gripsou_core::testkit::db_test]
async fn status_is_scoped_to_the_caller(pool: PgPool) {
    let a = seed_user(&pool, "a@t.local").await;
    let b = seed_user(&pool, "b@t.local").await;
    let sa = seed_session(&pool, a).await;
    let sb = seed_session(&pool, b).await;
    enrol(&pool, &sa).await;
    let st_a = status(State(pool.clone()), sa.clone()).await.unwrap().0;
    let st_b = status(State(pool.clone()), sb.clone()).await.unwrap().0;
    assert!(st_a.totp);
    assert_eq!(st_a.recovery_remaining, 10);
    assert!(!st_b.totp);
    assert_eq!(st_b.recovery_remaining, 0);
}
