use crate::auth::soft::{Soft, passkeys};
use crate::kit::{
    enable_totp, local, login_outcome, reauth_token, seed_session, seed_user, sessions, throttles,
};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use gripsou_api::Passkeys;
use gripsou_api::auth::challenge::check_reauth;
use gripsou_api::auth::client::Client;
use gripsou_api::auth::passkey::{
    register, register_options, remove, rename, sign_in, sign_in_options,
};
use gripsou_api::auth::throttle::{self, Throttles};
use gripsou_api::auth::{AuthUser, dto, mfa};
use gripsou_api::error::{ApiError, Json};
use gripsou_core::repo::login_challenge::ChallengeKind;
use gripsou_core::repo::passkey as repo;
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

#[test]
fn accepts_https_and_localhost_http() {
    for ok in [
        "https://gripsou.example.com",
        "https://gripsou.example.com/",
        "http://localhost:5173",
    ] {
        assert!(Passkeys::parse(Some(ok)).is_ok(), "{ok}");
    }
}

#[test]
fn refuses_missing_insecure_ip_and_path() {
    for (raw, needle) in [
        (None, "must be set"),
        (Some(""), "must be set"),
        (Some("not a url"), "not a valid address"),
        (Some("http://gripsou.example.com"), "https://"),
        (Some("https://192.168.1.2"), "not an IP"),
        (Some("https://gripsou.example.com/app"), "without a path"),
    ] {
        let err = Passkeys::parse(raw).err().expect("refused");
        assert!(err.contains(needle), "{raw:?}: {err}");
    }
}

fn firefox() -> Client {
    Client {
        user_agent: "Mozilla/5.0 (X11; Linux x86_64; rv:131.0) Gecko/20100101 Firefox/131.0".into(),
        ..local()
    }
}

async fn options(
    pool: &PgPool,
    a: &AuthUser,
    reauth: &str,
) -> Result<dto::PasskeyOptions, ApiError> {
    register_options(
        State(pool.clone()),
        State(passkeys()),
        a.clone(),
        Json(dto::FactorSetupReq {
            reauth: Some(reauth.into()),
        }),
    )
    .await
    .map(|j| j.0)
}

async fn finish(
    pool: &PgPool,
    a: &AuthUser,
    reauth: &str,
    o: &dto::PasskeyOptions,
    soft: &mut Soft,
) -> Result<dto::PasskeyInfo, ApiError> {
    register(
        State(pool.clone()),
        State(passkeys()),
        firefox(),
        a.clone(),
        Json(dto::PasskeyRegisterReq {
            reauth: Some(reauth.into()),
            challenge: o.challenge.clone(),
            credential: soft.register(&o.options),
        }),
    )
    .await
    .map(|j| j.0)
}

async fn add_passkey(pool: &PgPool, a: &AuthUser, soft: &mut Soft) -> (dto::PasskeyInfo, Vec<u8>) {
    let before = gripsou_core::repo::passkey::credential_ids(pool, a.user_id)
        .await
        .unwrap();
    let reauth = reauth_token(pool, a, "hunter22").await;
    let o = options(pool, a, &reauth).await.unwrap();
    let info = finish(pool, a, &reauth, &o, soft).await.unwrap();
    let cred = gripsou_core::repo::passkey::credential_ids(pool, a.user_id)
        .await
        .unwrap()
        .into_iter()
        .find(|c| !before.contains(c))
        .unwrap();
    (info, cred)
}

#[gripsou_core::testkit::db_test]
async fn adding_a_passkey_names_it_lists_it_and_signs_out_other_sessions(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let a = seed_session(&pool, u).await;
    let _other = seed_session(&pool, u).await;
    let (info, _) = add_passkey(&pool, &a, &mut Soft::new()).await;
    assert_eq!(info.name, "Firefox on Linux");
    assert_eq!(sessions(&pool, u).await, 1);
    let st = mfa::status(State(pool.clone()), a.clone()).await.unwrap().0;
    assert_eq!(st.passkeys.len(), 1);
    assert!(!st.totp, "a passkey doesn't turn two-factor on");
}

#[gripsou_core::testkit::db_test]
async fn adding_needs_no_reauth_until_the_welcome_is_done(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let a = seed_session(&pool, u).await;
    let start = || {
        register_options(
            State(pool.clone()),
            State(passkeys()),
            a.clone(),
            Json(dto::FactorSetupReq { reauth: None }),
        )
    };
    let o = start().await.expect("options at the welcome flow").0;
    let mut soft = Soft::new();
    register(
        State(pool.clone()),
        State(passkeys()),
        firefox(),
        a.clone(),
        Json(dto::PasskeyRegisterReq {
            reauth: None,
            challenge: o.challenge.clone(),
            credential: soft.register(&o.options),
        }),
    )
    .await
    .expect("added at the welcome flow");
    gripsou_core::repo::user::finish_welcome(&pool, u)
        .await
        .unwrap();
    assert_eq!(start().await.err().unwrap(), ApiError::ReauthRequired);
}

#[gripsou_core::testkit::db_test]
async fn adding_needs_a_fresh_reauth_of_the_caller(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let v = seed_user(&pool, "b@t.local").await;
    let a = seed_session(&pool, u).await;
    let b = seed_session(&pool, v).await;
    assert_eq!(
        options(&pool, &a, "nope").await.err().unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let theirs = reauth_token(&pool, &b, "hunter22").await;
    assert_eq!(
        options(&pool, &a, &theirs).await.err().unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let reauth = reauth_token(&pool, &a, "hunter22").await;
    let o = options(&pool, &a, &reauth).await.unwrap();
    let o2 = options(&pool, &a, &reauth).await.unwrap();
    let mut soft = Soft::new();
    finish(&pool, &a, &reauth, &o2, &mut soft).await.unwrap();
    assert_eq!(
        finish(&pool, &a, &reauth, &o, &mut soft)
            .await
            .err()
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
}

#[gripsou_core::testkit::db_test]
async fn a_refused_credential_keeps_the_token_for_a_retry(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let a = seed_session(&pool, u).await;
    let reauth = reauth_token(&pool, &a, "hunter22").await;
    let o = options(&pool, &a, &reauth).await.unwrap();
    let o_other = options(&pool, &a, &reauth).await.unwrap();
    let mut soft = Soft::new();
    let wrong = soft.register(&o_other.options);
    let err = register(
        State(pool.clone()),
        State(passkeys()),
        firefox(),
        a.clone(),
        Json(dto::PasskeyRegisterReq {
            reauth: Some(reauth.clone()),
            challenge: o.challenge.clone(),
            credential: wrong,
        }),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    finish(&pool, &a, &reauth, &o, &mut soft)
        .await
        .expect("retry works");
}

#[gripsou_core::testkit::db_test]
async fn rename_and_delete_are_scoped_to_the_owner(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let v = seed_user(&pool, "b@t.local").await;
    let a = seed_session(&pool, u).await;
    let b = seed_session(&pool, v).await;
    let (info, _) = add_passkey(&pool, &a, &mut Soft::new()).await;
    let ren = |s: &AuthUser, name: &str| {
        rename(
            State(pool.clone()),
            s.clone(),
            Path(info.id),
            Json(dto::RenamePasskeyReq { name: name.into() }),
        )
    };
    assert_eq!(
        ren(&b, "x").await.err().unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ren(&a, "   ").await.err().unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        ren(&a, &"x".repeat(65)).await.err().unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(ren(&a, "  Phone  ").await.unwrap(), StatusCode::NO_CONTENT);
    let st = mfa::status(State(pool.clone()), a.clone()).await.unwrap().0;
    assert_eq!(st.passkeys[0].name, "Phone");
    assert_eq!(
        remove(State(pool.clone()), b.clone(), Path(info.id))
            .await
            .err()
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        remove(State(pool.clone()), a.clone(), Path(info.id))
            .await
            .unwrap(),
        StatusCode::NO_CONTENT
    );
}

#[gripsou_core::testkit::db_test]
async fn options_require_what_passwordless_needs_and_exclude_existing(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let a = seed_session(&pool, u).await;
    let reauth = reauth_token(&pool, &a, "hunter22").await;
    let o = options(&pool, &a, &reauth).await.unwrap();
    let sel = &o.options["authenticatorSelection"];
    assert_eq!(sel["residentKey"], "required");
    assert_eq!(sel["requireResidentKey"], true);
    assert_eq!(sel["userVerification"], "required");

    let (_, cred) = add_passkey(&pool, &a, &mut Soft::new()).await;
    let reauth = reauth_token(&pool, &a, "hunter22").await;
    let o2 = options(&pool, &a, &reauth).await.unwrap();
    let excluded: Vec<webauthn_rs::prelude::CredentialID> = serde_json::from_value(
        o2.options["excludeCredentials"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].clone())
            .collect(),
    )
    .unwrap();
    assert_eq!(excluded.len(), 1);
    assert_eq!(excluded[0].as_ref(), cred.as_slice());
}

#[gripsou_core::testkit::db_test]
async fn a_credential_already_saved_is_a_conflict_and_keeps_the_token(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let v = seed_user(&pool, "b@t.local").await;
    let a = seed_session(&pool, u).await;
    let reauth = reauth_token(&pool, &a, "hunter22").await;
    let o = options(&pool, &a, &reauth).await.unwrap();
    let mut soft = Soft::new();
    let credential = soft.register(&o.options);
    let cred_id: &[u8] = credential.raw_id.as_ref();
    repo::insert(&pool, v, cred_id, &serde_json::json!({}), "theirs")
        .await
        .unwrap()
        .unwrap();
    let err = register(
        State(pool.clone()),
        State(passkeys()),
        firefox(),
        a.clone(),
        Json(dto::PasskeyRegisterReq {
            reauth: Some(reauth.clone()),
            challenge: o.challenge.clone(),
            credential,
        }),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(err.status(), StatusCode::CONFLICT);
    check_reauth(&pool, u, &reauth).await.expect("token kept");
    assert_eq!(repo::list(&pool, u).await.unwrap().len(), 0);
}

async fn start_passwordless(
    pool: &PgPool,
    t: &Arc<Throttles>,
) -> Result<dto::PasskeyOptions, ApiError> {
    sign_in_options(
        State(pool.clone()),
        State(passkeys()),
        State(t.clone()),
        firefox(),
    )
    .await
    .map(|j| j.0)
}

async fn passwordless(
    pool: &PgPool,
    t: &Arc<Throttles>,
    soft: &mut Soft,
    cred: &[u8],
    user: Uuid,
) -> Result<dto::LoginResponse, ApiError> {
    let o = start_passwordless(pool, t).await?;
    let credential = soft.sign(&o.options, Some(cred), Some(user));
    sign_in(
        State(pool.clone()),
        State(passkeys()),
        State(t.clone()),
        firefox(),
        Json(dto::PasskeySignInReq {
            challenge: o.challenge,
            credential,
            remember: true,
        }),
    )
    .await
    .map(|j| j.0)
}

#[gripsou_core::testkit::db_test]
async fn passwordless_sign_in_makes_a_session_and_records_the_use(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let a = seed_session(&pool, u).await;
    let mut soft = Soft::new();
    let (_, cred) = add_passkey(&pool, &a, &mut soft).await;
    let t = throttles();
    let resp = passwordless(&pool, &t, &mut soft, &cred, u)
        .await
        .expect("signed in");
    assert_eq!(resp.user.email, "a@t.local");
    assert_eq!(sessions(&pool, u).await, 2);
    let st = mfa::status(State(pool.clone()), a.clone()).await.unwrap().0;
    assert!(st.passkeys[0].last_used_at.is_some());
    passwordless(&pool, &t, &mut soft, &cred, u)
        .await
        .expect("second sign-in");
}

#[gripsou_core::testkit::db_test]
async fn passwordless_refuses_a_deleted_passkey_a_wrong_user_and_a_reused_challenge(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let v = seed_user(&pool, "b@t.local").await;
    let a = seed_session(&pool, u).await;
    let mut soft = Soft::new();
    let (info, cred) = add_passkey(&pool, &a, &mut soft).await;
    let t = throttles();
    let e = passwordless(&pool, &t, &mut soft, &cred, v)
        .await
        .err()
        .unwrap();
    assert_eq!(
        (e.status(), e.message()),
        (StatusCode::BAD_REQUEST, "passkey not accepted")
    );
    let o = start_passwordless(&pool, &t).await.unwrap();
    let c1 = soft.sign(&o.options, Some(&cred), Some(u));
    let c2 = soft.sign(&o.options, Some(&cred), Some(u));
    let req = |credential| {
        Json(dto::PasskeySignInReq {
            challenge: o.challenge.clone(),
            credential,
            remember: false,
        })
    };
    let first = sign_in(
        State(pool.clone()),
        State(passkeys()),
        State(t.clone()),
        firefox(),
        req(c1),
    )
    .await
    .expect("first answer signs in")
    .0;
    assert_eq!(first.user.email, "a@t.local");
    let e = sign_in(
        State(pool.clone()),
        State(passkeys()),
        State(t.clone()),
        firefox(),
        req(c2),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(
        (e.status(), e.message()),
        (StatusCode::GONE, "challenge expired")
    );
    remove(State(pool.clone()), a.clone(), Path(info.id))
        .await
        .unwrap();
    let e = passwordless(&pool, &t, &mut soft, &cred, u)
        .await
        .err()
        .unwrap();
    assert_eq!(e.status(), StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn passwordless_failures_are_throttled_per_ip(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let v = seed_user(&pool, "b@t.local").await;
    let a = seed_session(&pool, u).await;
    let mut soft = Soft::new();
    let (_, cred) = add_passkey(&pool, &a, &mut soft).await;
    let t = throttles();
    for _ in 0..throttle::IP.free_failures {
        let e = passwordless(&pool, &t, &mut soft, &cred, v)
            .await
            .err()
            .unwrap();
        assert_eq!(e.status(), StatusCode::BAD_REQUEST);
    }
    let e = passwordless(&pool, &t, &mut soft, &cred, u)
        .await
        .err()
        .unwrap();
    assert_eq!(e.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[gripsou_core::testkit::db_test]
async fn passwordless_options_alone_are_throttled_per_ip(pool: PgPool) {
    let t = throttles();
    for _ in 0..throttle::IP.free_failures {
        start_passwordless(&pool, &t).await.expect("let through");
    }
    let e = start_passwordless(&pool, &t).await.err().unwrap();
    assert_eq!(e.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        matches!(e, ApiError::TooMany { retry_after } if retry_after > 0),
        "says how long to wait"
    );
    let stored: i64 = sqlx::query_scalar("select count(*) from login_challenge where kind = $1")
        .bind(ChallengeKind::PasskeyLogin)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, i64::from(throttle::IP.free_failures));
}

#[gripsou_core::testkit::db_test]
async fn a_passwordless_success_gives_back_its_ip_attempt(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let v = seed_user(&pool, "b@t.local").await;
    let a = seed_session(&pool, u).await;
    let mut soft = Soft::new();
    let (_, cred) = add_passkey(&pool, &a, &mut soft).await;
    let t = throttles();
    for _ in 0..throttle::IP.free_failures - 1 {
        let _ = passwordless(&pool, &t, &mut soft, &cred, v).await;
    }
    passwordless(&pool, &t, &mut soft, &cred, u)
        .await
        .expect("signed in");
    passwordless(&pool, &t, &mut soft, &cred, u)
        .await
        .expect("not throttled");
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn browser_registration(
    c: &webauthn_rs::prelude::RegisterPublicKeyCredential,
) -> serde_json::Value {
    serde_json::json!({
        "id": c.id,
        "rawId": b64(c.raw_id.as_ref()),
        "response": {
            "clientDataJSON": b64(c.response.client_data_json.as_ref()),
            "attestationObject": b64(c.response.attestation_object.as_ref()),
            "authenticatorData": b64(b"authenticator data"),
            "transports": ["internal", "hybrid"],
            "publicKeyAlgorithm": -7,
            "publicKey": b64(b"spki public key"),
        },
        "authenticatorAttachment": "platform",
        "clientExtensionResults": { "credProps": { "rk": true } },
        "type": "public-key",
    })
}

fn browser_authentication(c: &webauthn_rs::prelude::PublicKeyCredential) -> serde_json::Value {
    serde_json::json!({
        "id": c.id,
        "rawId": b64(c.raw_id.as_ref()),
        "response": {
            "clientDataJSON": b64(c.response.client_data_json.as_ref()),
            "authenticatorData": b64(c.response.authenticator_data.as_ref()),
            "signature": b64(c.response.signature.as_ref()),
            "userHandle": c.response.user_handle.as_ref().map(|h| b64(h.as_ref())),
        },
        "authenticatorAttachment": "platform",
        "clientExtensionResults": {},
        "type": "public-key",
    })
}

#[gripsou_core::testkit::db_test]
async fn the_browser_librarys_json_is_accepted(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let a = seed_session(&pool, u).await;
    let mut soft = Soft::new();
    let reauth = reauth_token(&pool, &a, "hunter22").await;
    let o = options(&pool, &a, &reauth).await.unwrap();
    let body: dto::PasskeyRegisterReq = serde_json::from_value(serde_json::json!({
        "reauth": reauth,
        "challenge": o.challenge,
        "credential": browser_registration(&soft.register(&o.options)),
    }))
    .expect("registration JSON parses");
    let info = register(
        State(pool.clone()),
        State(passkeys()),
        firefox(),
        a.clone(),
        Json(body),
    )
    .await
    .expect("registered")
    .0;
    assert_eq!(info.name, "Firefox on Linux");
    let cred = repo::credential_ids(&pool, u).await.unwrap().remove(0);

    let t = throttles();
    let o = start_passwordless(&pool, &t).await.unwrap();
    let body: dto::PasskeySignInReq = serde_json::from_value(serde_json::json!({
        "challenge": o.challenge,
        "credential": browser_authentication(&soft.sign(&o.options, Some(&cred), Some(u))),
        "remember": false,
    }))
    .expect("sign-in JSON parses");
    let resp = sign_in(
        State(pool.clone()),
        State(passkeys()),
        State(t.clone()),
        firefox(),
        Json(body),
    )
    .await
    .expect("signed in")
    .0;
    assert_eq!(resp.user.email, "a@t.local");
}

#[gripsou_core::testkit::db_test]
async fn a_passkey_never_turns_two_factor_on(pool: PgPool) {
    let u = seed_user(&pool, "a@t.local").await;
    let a = seed_session(&pool, u).await;
    add_passkey(&pool, &a, &mut Soft::new()).await;
    let t = throttles();
    assert!(
        matches!(
            login_outcome(&pool, &t, "a@t.local", "hunter22", false).await,
            dto::LoginOutcome::Session(_)
        ),
        "passkey without two-factor: the password is enough"
    );
    enable_totp(&pool, u).await;
    assert!(matches!(
        login_outcome(&pool, &t, "a@t.local", "hunter22", false).await,
        dto::LoginOutcome::Mfa(_)
    ));
}
