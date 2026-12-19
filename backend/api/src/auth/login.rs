use crate::error::Json;
use axum::extract::State;
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Instant;

use crate::auth::challenge::{self, Mfa};
use crate::auth::client::Client;
use crate::auth::dto;
use crate::auth::throttle::{Account, Throttles};
use crate::auth::{factors, password, session};
use crate::error::ApiError;
use gripsou_core::crypto::EncryptionKey;
use gripsou_core::repo::{mfa, user};

pub async fn login(
    State(pool): State<PgPool>,
    State(throttles): State<Arc<Throttles>>,
    client: Client,
    Json(body): Json<dto::LoginReq>,
) -> Result<Json<dto::LoginOutcome>, ApiError> {
    let unauthorized = || ApiError::InvalidCredentials;
    let user_agent = client.user_agent.as_str();
    let ip = client.ip.as_str();
    if body.email.len() > password::MAX_EMAIL_LEN {
        return Err(unauthorized());
    }
    let creds = user::credentials_by_email(&pool, &body.email).await?;
    let account = creds
        .as_ref()
        .map_or(Account::Email(&body.email), |c| Account::User(c.id));
    let attempt = throttles.password(account, ip, Instant::now())?;
    let ok = password::verify_or_dummy_async(
        body.password.clone(),
        creds.as_ref().map(|c| c.password_hash.clone()),
    )
    .await?;
    let Some(creds) = creds.filter(|_| ok) else {
        tracing::warn!(email = %body.email, ip, user_agent, "login failed");
        return Err(unauthorized());
    };
    let status = mfa::status(&pool, creds.id).await?;
    if mfa::has_second_factor(&status) {
        drop(attempt);
        let token = challenge::issue(
            &pool,
            Some(creds.id),
            &Mfa {
                remember: body.remember,
            },
        )
        .await?;
        tracing::info!(user_id = %creds.id, ip, "mfa challenge issued");
        return Ok(Json(dto::LoginOutcome::Mfa(dto::MfaRequired {
            mfa_required: true,
            challenge: token,
        })));
    }
    attempt.succeeded();

    let resp = session::issue(&pool, &client, creds.id, body.remember).await?;
    tracing::info!(user_id = %creds.id, ip, user_agent, method = "password", "login succeeded");
    Ok(Json(dto::LoginOutcome::Session(resp)))
}

pub async fn login_verify(
    State(pool): State<PgPool>,
    State(throttles): State<Arc<Throttles>>,
    State(key): State<EncryptionKey>,
    client: Client,
    Json(body): Json<dto::LoginVerifyReq>,
) -> Result<Json<dto::LoginResponse>, ApiError> {
    let expired = || ApiError::ChallengeExpired;
    let user_agent = client.user_agent.as_str();
    let ip = client.ip.as_str();
    let user_id = challenge::find::<Mfa>(&pool, &body.challenge)
        .await?
        .and_then(|c| c.user_id)
        .ok_or_else(expired)?;
    let attempt = throttles.login_code(user_id, ip, Instant::now())?;

    let totp_step = match (&body.totp, &body.recovery_code) {
        (Some(code), None) => {
            let row = mfa::totp(&pool, user_id).await?.filter(|r| r.confirmed);
            match row {
                Some(row) => factors::check_totp(&key, &row.secret_enc, code)?,
                None => None,
            }
        }
        (None, Some(_)) => None,
        _ => {
            return Err(ApiError::bad_request("code required"));
        }
    };

    let mut tx = pool.begin().await?;
    let challenge = challenge::consume::<Mfa>(&mut *tx, &body.challenge)
        .await?
        .ok_or_else(expired)?;
    let method = match (totp_step, &body.recovery_code) {
        (Some(step), _) => mfa::use_totp_step(&mut *tx, user_id, step as i64)
            .await?
            .then_some(("totp", None)),
        (None, Some(code)) => {
            let hash = factors::hash_recovery_code(code);
            mfa::use_recovery_code(&mut tx, user_id, &hash)
                .await?
                .map(|remaining| ("recovery", Some(remaining)))
        }
        (None, None) => None,
    };
    let Some((method, remaining)) = method else {
        drop(tx);
        tracing::warn!(user_id = %user_id, ip, user_agent, step = "second_factor", "login failed");
        return Err(ApiError::bad_request("invalid code"));
    };
    tx.commit().await?;
    if let Some(remaining) = remaining {
        tracing::info!(user_id = %user_id, remaining, "recovery code used");
    }
    attempt.succeeded();
    let resp = session::issue(&pool, &client, user_id, challenge.state.remember).await?;
    tracing::info!(user_id = %user_id, ip, user_agent, method, "login succeeded");
    Ok(Json(resp))
}
