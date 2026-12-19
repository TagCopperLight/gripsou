use crate::error::Json;
use axum::extract::State;
use axum::http::StatusCode;
use gripsou_core::crypto::EncryptionKey;
use gripsou_core::repo::{mfa, session};
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Instant;

use crate::auth::challenge::{self, Reauth, spend_reauth};
use crate::auth::client::Client;
use crate::auth::dto;
use crate::auth::throttle::Throttles;
use crate::auth::{AuthUser, factors, password};
use crate::error::ApiError;

pub async fn reauth(
    State(pool): State<PgPool>,
    State(throttles): State<Arc<Throttles>>,
    client: Client,
    AuthUser { user_id, .. }: AuthUser,
    Json(body): Json<dto::ReauthReq>,
) -> Result<Json<dto::ReauthResponse>, ApiError> {
    password::check(&pool, &throttles, &client, user_id, &body.password).await?;
    let token = challenge::issue(&pool, Some(user_id), &Reauth {}).await?;
    Ok(Json(dto::ReauthResponse { reauth: token }))
}

pub async fn status(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<Json<dto::MfaStatus>, ApiError> {
    let (st, passkeys) = tokio::try_join!(
        mfa::status(&pool, user_id),
        gripsou_core::repo::passkey::list(&pool, user_id),
    )?;
    Ok(Json(dto::MfaStatus {
        totp: st.totp,
        recovery_remaining: st.recovery_remaining,
        passkeys: passkeys.into_iter().map(Into::into).collect(),
    }))
}

pub async fn totp_setup(
    State(pool): State<PgPool>,
    State(key): State<EncryptionKey>,
    AuthUser { user_id, .. }: AuthUser,
    Json(body): Json<dto::FactorSetupReq>,
) -> Result<Json<dto::TotpSetup>, ApiError> {
    let already = || ApiError::Conflict("authenticator already set up");
    if mfa::status(&pool, user_id).await?.totp {
        return Err(already());
    }
    if let Some(token) = challenge::factor_reauth(&pool, user_id, body.reauth.as_deref()).await? {
        spend_reauth(&pool, user_id, token).await?;
    }
    let profile = gripsou_core::repo::user::profile_by_id(&pool, user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let secret = factors::new_totp_secret();
    let enc = key.encrypt(&secret)?;
    if !mfa::upsert_unconfirmed_totp(&pool, user_id, &enc).await? {
        return Err(already());
    }
    let qr_svg = factors::qr_svg(&factors::otpauth_uri(&secret, &profile.email))?;
    Ok(Json(dto::TotpSetup {
        secret: factors::base32_secret(&secret),
        qr_svg,
    }))
}

pub async fn totp_confirm(
    State(pool): State<PgPool>,
    State(key): State<EncryptionKey>,
    State(throttles): State<Arc<Throttles>>,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
    Json(body): Json<dto::TotpConfirmReq>,
) -> Result<Json<dto::RecoveryCodes>, ApiError> {
    let no_setup = || ApiError::Conflict("no setup in progress");
    let row = mfa::totp(&pool, user_id)
        .await?
        .filter(|r| r.pending)
        .ok_or_else(no_setup)?;
    let attempt = throttles.setup_code(user_id, Instant::now())?;
    let Some(step) = factors::check_totp(&key, &row.secret_enc, &body.code)? else {
        tracing::warn!(user_id = %user_id, "totp confirm failed");
        return Err(ApiError::bad_request("invalid code"));
    };
    let codes = factors::new_recovery_codes();
    if !mfa::confirm_totp(&pool, user_id, &row.secret_enc, step as i64, &codes.hashes).await? {
        return Err(no_setup());
    }
    attempt.succeeded();
    session::delete_all(&pool, user_id, Some(session_id)).await?;
    tracing::info!(user_id = %user_id, "totp enabled");
    Ok(Json(dto::RecoveryCodes {
        recovery_codes: codes.plain,
    }))
}

pub async fn totp_remove(
    State(pool): State<PgPool>,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
    Json(body): Json<dto::ReauthTokenReq>,
) -> Result<StatusCode, ApiError> {
    let none = || ApiError::NotFound("no authenticator set up");
    if !mfa::status(&pool, user_id).await?.totp {
        return Err(none());
    }
    spend_reauth(&pool, user_id, &body.reauth).await?;
    if !mfa::delete_totp(&pool, user_id).await? {
        return Err(none());
    }
    session::delete_all(&pool, user_id, Some(session_id)).await?;
    tracing::info!(user_id = %user_id, "totp removed");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn recovery_regenerate(
    State(pool): State<PgPool>,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
    Json(body): Json<dto::ReauthTokenReq>,
) -> Result<Json<dto::RecoveryCodes>, ApiError> {
    if !mfa::status(&pool, user_id).await?.totp {
        return Err(ApiError::Conflict("no authenticator set up"));
    }
    spend_reauth(&pool, user_id, &body.reauth).await?;
    let codes = factors::new_recovery_codes();
    mfa::replace_recovery_codes(&pool, user_id, &codes.hashes).await?;
    session::delete_all(&pool, user_id, Some(session_id)).await?;
    tracing::info!(user_id = %user_id, "recovery codes regenerated");
    Ok(Json(dto::RecoveryCodes {
        recovery_codes: codes.plain,
    }))
}
