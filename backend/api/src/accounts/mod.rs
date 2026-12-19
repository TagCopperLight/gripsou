pub mod dto;

use axum::extract::{Path, Query, State};
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, Json};
use crate::routes::Routes;
use crate::wire::RangeParams;

pub async fn net_worth(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Query(p): Query<RangeParams>,
) -> Result<Json<dto::NetWorthResponse>, ApiError> {
    let (from, to) = p.window(&pool, user_id).await?;
    let rows = gripsou_core::repo::valuation::net_worth_series(&pool, user_id, from, to).await?;
    Ok(Json(dto::NetWorthResponse::from_rows(&rows)))
}

pub async fn accounts(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<Json<Vec<dto::Account>>, ApiError> {
    let rows = gripsou_core::repo::valuation::accounts(&pool, user_id).await?;
    let providers = jobs.providers();
    Ok(Json(
        rows.into_iter()
            .map(|r| dto::Account::from_row(r, providers.logos()))
            .collect(),
    ))
}

pub async fn account_series(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Query(p): Query<RangeParams>,
) -> Result<Json<dto::AccountSeriesResponse>, ApiError> {
    let (from, to) = p.window(&pool, user_id).await?;
    let rows = gripsou_core::repo::valuation::account_series(&pool, user_id, from, to).await?;
    Ok(Json(dto::AccountSeriesResponse::from_rows(rows)))
}

pub async fn account_types(State(pool): State<PgPool>) -> Result<Json<Vec<String>>, ApiError> {
    Ok(Json(gripsou_core::repo::account::type_keys(&pool).await?))
}

pub async fn update_account(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<dto::UpdateAccountReq>,
) -> Result<Json<dto::UpdatedAccount>, ApiError> {
    let updated = gripsou_core::repo::account::update_account(
        &pool,
        user_id,
        id,
        &body.name,
        &body.type_key,
        &body.color,
    )
    .await?
    .ok_or(ApiError::NotFound("account not found"))?;
    Ok(Json(dto::UpdatedAccount::from_row(updated)))
}

pub(crate) fn routes() -> Routes {
    Routes::default()
        .get("/dashboard/net-worth", net_worth)
        .get("/accounts", accounts)
        .get("/accounts/series", account_series)
        .patch("/accounts/{id}", update_account)
        .get("/account-types", account_types)
}
