pub mod dto;

use crate::error::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use gripsou_core::repo::lot::{self, LotChanges, NewLot};
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::ApiError;
use crate::routes::Routes;
use crate::wire::RangeParams;

pub async fn holdings(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<Json<Vec<dto::Holding>>, ApiError> {
    let rows = gripsou_core::repo::valuation::holdings(&pool, user_id).await?;
    let providers = jobs.providers();
    Ok(Json(
        rows.into_iter()
            .map(|r| dto::Holding::from_row(r, providers.logos()))
            .collect(),
    ))
}

pub async fn investment_returns(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<Json<dto::InvestmentReturns>, ApiError> {
    let (inputs, accounts) = tokio::try_join!(
        gripsou_core::repo::returns::load(&pool, user_id),
        gripsou_core::repo::valuation::valued_account_meta(&pool, user_id),
    )?;
    let r = gripsou_core::returns::returns(&inputs.positions, &inputs.flows, inputs.today);

    let rows = r
        .accounts
        .iter()
        .filter_map(|a| {
            let acc = accounts.iter().find(|x| x.account_id == a.account_id)?;
            Some(dto::ReturnAccount {
                id: a.account_id.to_string(),
                name: acc.name.clone(),
                color: acc.color.clone(),
                source: crate::accounts::dto::source_name_parts(
                    acc.institution_name.as_deref(),
                    &acc.provider_key,
                ),
                missing: a
                    .figures
                    .missing
                    .iter()
                    .map(|m| dto::MissingHolding {
                        id: m.holding_id.to_string(),
                        name: m.name.clone(),
                    })
                    .collect(),
                figures: dto::ReturnFigures::from_scope(&a.figures),
            })
        })
        .collect();

    Ok(Json(dto::InvestmentReturns {
        today: inputs.today.to_string(),
        total: dto::ReturnFigures::from_scope(&r.total),
        accounts: rows,
    }))
}

pub async fn holding_prices(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
    Query(p): Query<RangeParams>,
) -> Result<Json<Vec<dto::PricePoint>>, ApiError> {
    let (from, to) = p.window(&pool, user_id).await?;
    let rows = gripsou_core::repo::valuation::holding_prices(
        &pool,
        user_id,
        id,
        from.and_hms_opt(0, 0, 0).unwrap().and_utc(),
        to.and_hms_opt(23, 59, 59).unwrap().and_utc(),
    )
    .await?;
    Ok(Json(
        rows.into_iter().map(dto::PricePoint::from_row).collect(),
    ))
}

fn parse_lot_adds(adds: &[dto::LotEntry]) -> Result<Vec<NewLot>, ApiError> {
    adds.iter()
        .map(|a| {
            NewLot::parse(a.kind, a.date, &a.quantity, &a.unit_price, a.fee.as_deref())
                .map_err(|e| ApiError::bad_request(e.to_string()))
        })
        .collect()
}

pub async fn save_lots(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(holding_id): Path<Uuid>,
    Json(req): Json<dto::SaveLotsReq>,
) -> Result<StatusCode, ApiError> {
    let changes = LotChanges::edit(parse_lot_adds(&req.adds)?, req.deletes);
    lot::save(&pool, user_id, holding_id, &changes).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn holding_lots(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(holding_id): Path<Uuid>,
) -> Result<Json<Vec<dto::Lot>>, ApiError> {
    let rows = gripsou_core::repo::lot::list_lots(&pool, user_id, holding_id).await?;
    Ok(Json(rows.into_iter().map(dto::Lot::from_row).collect()))
}

pub async fn lot_suggestions(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(holding_id): Path<Uuid>,
) -> Result<Json<Vec<dto::LotSuggestion>>, ApiError> {
    let rows = gripsou_core::repo::lot_suggest::suggest_lots(&pool, user_id, holding_id).await?;
    Ok(Json(
        rows.into_iter()
            .map(dto::LotSuggestion::from_suggestion)
            .collect(),
    ))
}

pub async fn preview_lots(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(holding_id): Path<Uuid>,
    Json(req): Json<dto::PreviewLotsReq>,
) -> Result<Json<dto::BasisPreview>, ApiError> {
    let changes = LotChanges::replace_manual(parse_lot_adds(&req.rows)?);
    let preview = lot::basis_preview(&pool, user_id, holding_id, &changes).await?;
    Ok(Json(dto::BasisPreview::from_core(preview)))
}

pub(crate) fn routes() -> Routes {
    Routes::default()
        .get("/holdings", holdings)
        .get("/investments/returns", investment_returns)
        .get("/holdings/{id}/prices", holding_prices)
        .get("/holdings/{id}/lots", holding_lots)
        .put("/holdings/{id}/lots", save_lots)
        .post("/holdings/{id}/lots/preview", preview_lots)
        .get("/holdings/{id}/lots/suggestions", lot_suggestions)
}
