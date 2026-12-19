use crate::error::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use gripsou_core::repo::session;
use gripsou_core::repo::user::AdminGuarded;
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

use crate::auth::client::Client;
use crate::auth::dto;
use crate::auth::throttle::Throttles;
use crate::auth::{AuthUser, password};
use crate::error::ApiError;

pub async fn me(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<Json<dto::SessionUser>, ApiError> {
    let profile = gripsou_core::repo::user::profile_by_id(&pool, user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    Ok(Json(dto::SessionUser::from_profile(&profile)))
}

pub async fn finish_welcome(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<StatusCode, ApiError> {
    if !gripsou_core::repo::user::finish_welcome(&pool, user_id).await? {
        return Err(ApiError::Unauthorized);
    }
    tracing::info!(user_id = %user_id, "welcome finished");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn update_profile(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Json(body): Json<dto::UpdateProfileReq>,
) -> Result<Json<dto::SessionUser>, ApiError> {
    let name = body.name.trim();
    let email = body.email.trim();
    if name.is_empty() || email.is_empty() {
        return Err(ApiError::bad_request("name and email are required"));
    }
    let profile = gripsou_core::repo::user::update_profile(&pool, user_id, name, email)
        .await
        .map_err(ApiError::conflict_on_unique("email is already in use"))?
        .ok_or(ApiError::Unauthorized)?;
    tracing::info!(user_id = %user_id, "profile changed");
    Ok(Json(dto::SessionUser::from_profile(&profile)))
}

pub async fn logout(
    State(pool): State<PgPool>,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
) -> Result<StatusCode, ApiError> {
    session::delete(&pool, user_id, session_id).await?;
    tracing::info!(user_id = %user_id, "logout");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_sessions(
    State(pool): State<PgPool>,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
) -> Result<Json<Vec<dto::SessionDto>>, ApiError> {
    let rows = session::list_for_user(&pool, user_id).await?;
    Ok(Json(
        rows.into_iter()
            .map(|s| dto::SessionDto::from_row(s, session_id))
            .collect(),
    ))
}

pub async fn revoke_session(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let deleted = session::delete(&pool, user_id, id).await?;
    if deleted {
        tracing::info!(user_id = %user_id, session_id = %id, "session revoked");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("session not found"))
    }
}

pub async fn revoke_other_sessions(
    State(pool): State<PgPool>,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
) -> Result<StatusCode, ApiError> {
    session::delete_all(&pool, user_id, Some(session_id)).await?;
    tracing::info!(user_id = %user_id, "other sessions revoked");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn change_password(
    State(pool): State<PgPool>,
    State(throttles): State<Arc<Throttles>>,
    client: Client,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
    Json(body): Json<dto::ChangePasswordReq>,
) -> Result<StatusCode, ApiError> {
    password::validate_new(&body.new_password)?;
    password::check(&pool, &throttles, &client, user_id, &body.current_password).await?;
    let new_hash = password::hash_async(body.new_password.clone()).await?;
    gripsou_core::repo::user::update_password(&pool, user_id, &new_hash).await?;
    session::delete_all(&pool, user_id, Some(session_id)).await?;
    tracing::info!(user_id = %user_id, "password changed");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_account(
    State(pool): State<PgPool>,
    State(throttles): State<Arc<Throttles>>,
    client: Client,
    AuthUser { user_id, .. }: AuthUser,
    Json(body): Json<dto::DeleteAccountReq>,
) -> Result<StatusCode, ApiError> {
    password::check(&pool, &throttles, &client, user_id, &body.password).await?;
    match gripsou_core::repo::user::delete_user(&pool, user_id).await? {
        AdminGuarded::Done => {}
        AdminGuarded::NotFound => return Err(ApiError::Unauthorized),
        AdminGuarded::LastAdmin => return Err(ApiError::Conflict("cannot delete the last admin")),
    }
    tracing::info!(user_id = %user_id, "account deleted");
    Ok(StatusCode::NO_CONTENT)
}
