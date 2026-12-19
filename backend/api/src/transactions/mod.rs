pub mod dto;

use axum::extract::{Query, State};
use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, Json};
use crate::routes::Routes;
use gripsou_core::repo::budget::transactions::{self as repo, TransactionFilters, TypeBucket};

#[derive(Deserialize, Clone, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields)]
pub struct TransactionParams {
    pub search: Option<String>,
    pub account_id: Option<Uuid>,
    #[ts(as = "Option<TypeBucket>")]
    pub bucket: Option<String>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub category_ids: Option<String>,
    pub tag_ids: Option<String>,
    pub uncategorized: Option<bool>,
    pub needs_review: Option<bool>,
    pub include_transfers: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub const LIMIT_DEFAULT: i64 = 200;
pub const LIMIT_MAX: i64 = 500;

impl TransactionParams {
    pub async fn filters(
        self,
        pool: &PgPool,
        user_id: Uuid,
    ) -> Result<TransactionFilters, ApiError> {
        let review_threshold = gripsou_core::repo::prefs::review_threshold(pool, user_id).await?;
        Ok(TransactionFilters {
            search: self.search.filter(|s| !s.trim().is_empty()),
            account_id: self.account_id,
            bucket: parse_bucket(self.bucket.as_deref())?,
            from: self.from,
            to: self.to,
            category_ids: parse_ids(self.category_ids.as_deref())?,
            tag_ids: parse_ids(self.tag_ids.as_deref())?,
            uncategorized: self.uncategorized.unwrap_or(false),
            needs_review: self.needs_review.unwrap_or(false),
            include_transfers: self.include_transfers.unwrap_or(false),
            review_threshold,
            limit: self.limit.unwrap_or(LIMIT_DEFAULT).clamp(1, LIMIT_MAX),
            offset: self.offset.unwrap_or(0).max(0),
        })
    }
}

fn parse_ids(raw: Option<&str>) -> Result<Vec<Uuid>, ApiError> {
    match raw {
        None => Ok(vec![]),
        Some(s) if s.trim().is_empty() => Ok(vec![]),
        Some(s) => s
            .split(',')
            .map(|p| {
                Uuid::parse_str(p.trim())
                    .map_err(|_| ApiError::BadRequest(format!("invalid id: {p}")))
            })
            .collect(),
    }
}

fn parse_bucket(raw: Option<&str>) -> Result<TypeBucket, ApiError> {
    match raw.unwrap_or_default() {
        s if s.trim().is_empty() => Ok(TypeBucket::default()),
        s => TypeBucket::parse(s).ok_or(ApiError::BadRequest(format!("invalid bucket: {s}"))),
    }
}

pub async fn transactions(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
    Query(p): Query<TransactionParams>,
) -> Result<Json<Vec<dto::Transaction>>, ApiError> {
    let filters = p.filters(&pool, user_id).await?;
    let rows = repo::transactions(&pool, user_id, &filters).await?;
    let mut tags = if rows.is_empty() {
        std::collections::HashMap::new()
    } else {
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        repo::tags_for_transactions(&pool, user_id, &ids).await?
    };
    let providers = jobs.providers();
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let row_tags = tags.remove(&r.id).unwrap_or_default();
                dto::Transaction::from_row(r, row_tags, providers.logos())
            })
            .collect(),
    ))
}

pub async fn transaction_count_summary(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Query(p): Query<TransactionParams>,
) -> Result<Json<dto::CountsDto>, ApiError> {
    let filters = p.filters(&pool, user_id).await?;
    let c = repo::transaction_counts(&pool, user_id, &filters).await?;
    Ok(Json(dto::CountsDto {
        matching: c.matching,
        total: c.total,
        uncategorized: c.uncategorized,
        selectable: c.selectable,
        matching_total: c.matching_total.to_string(),
        fx_missing: c.fx_missing,
    }))
}

pub(crate) fn routes() -> Routes {
    Routes::default()
        .get("/transactions", transactions)
        .get("/transactions/counts", transaction_count_summary)
}
