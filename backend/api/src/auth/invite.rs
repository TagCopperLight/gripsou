use crate::error::Json;
use axum::extract::{Path, State};
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::client::Client;
use crate::auth::dto;
use crate::auth::{self, password, session};
use crate::error::ApiError;
use gripsou_core::repo::invite_token::{self, TokenKind};

pub async fn mint(
    pool: &PgPool,
    kind: TokenKind,
    user_id: Option<Uuid>,
    created_by: Uuid,
) -> Result<String, ApiError> {
    let token = auth::generate_token();
    invite_token::create(
        pool,
        kind,
        user_id,
        created_by,
        &auth::hash_token_str(&token),
    )
    .await?;
    Ok(token)
}

pub async fn token_info(
    State(pool): State<PgPool>,
    Path(token): Path<String>,
) -> Result<Json<dto::TokenInfoResp>, ApiError> {
    let hash = auth::hash_token_str(&token);
    let info = invite_token::find_valid(&pool, &hash)
        .await?
        .ok_or(ApiError::NotFound("invalid token"))?;
    Ok(Json(dto::TokenInfoResp {
        token_type: info.token_type,
        email: info.email,
    }))
}

pub fn new_account_fields<'a>(
    email: &'a str,
    name: &'a str,
    password: &str,
) -> Result<(&'a str, &'a str), ApiError> {
    let (email, name) = (email.trim(), name.trim());
    if email.is_empty() || name.is_empty() {
        return Err(ApiError::bad_request("email and name are required"));
    }
    password::validate_new(password)?;
    Ok((email, name))
}

pub async fn redeem_invite(
    State(pool): State<PgPool>,
    client: Client,
    Path(token): Path<String>,
    Json(body): Json<dto::RedeemInviteReq>,
) -> Result<Json<dto::LoginResponse>, ApiError> {
    let (email, name) = new_account_fields(&body.email, &body.name, &body.password)?;
    let hash = auth::hash_token_str(&token);
    let pw_hash = password::hash_async(body.password.clone()).await?;
    let user_id = invite_token::redeem_invite(&pool, &hash, email, name, &pw_hash)
        .await
        .map_err(ApiError::conflict_on_unique(
            "an account with this email already exists",
        ))?
        .ok_or(ApiError::NotFound("invalid token"))?;
    let resp = session::issue(&pool, &client, user_id, true).await?;
    tracing::info!(user_id = %user_id, "invite redeemed");
    Ok(Json(resp))
}

pub async fn redeem_reset(
    State(pool): State<PgPool>,
    client: Client,
    Path(token): Path<String>,
    Json(body): Json<dto::RedeemResetReq>,
) -> Result<Json<dto::LoginResponse>, ApiError> {
    password::validate_new(&body.password)?;
    let hash = auth::hash_token_str(&token);
    let pw_hash = password::hash_async(body.password.clone()).await?;
    let (user_id, cleared) = invite_token::redeem_reset(&pool, &hash, &pw_hash)
        .await?
        .ok_or(ApiError::NotFound("invalid token"))?;
    if cleared.any() {
        tracing::info!(user_id = %user_id, reason = "reset", "second factors cleared");
    }
    let resp = session::issue(&pool, &client, user_id, true).await?;
    tracing::info!(user_id = %user_id, "reset link redeemed");
    Ok(Json(resp))
}
