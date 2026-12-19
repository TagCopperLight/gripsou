pub mod dto;

use crate::routes::Routes;
use axum::extract::{DefaultBodyLimit, OriginalUri, Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use gripsou_jobs::ConnectError;
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, Json};

pub async fn connections(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<Json<Vec<dto::ProviderGroup>>, ApiError> {
    let (conns, accounts) = tokio::try_join!(
        gripsou_core::repo::connection::list_connections(&pool, user_id),
        gripsou_core::repo::connection::list_connection_accounts(&pool, user_id),
    )?;
    Ok(Json(dto::ProviderGroup::tree(
        conns,
        accounts,
        &jobs.providers(),
    )))
}

pub async fn sync_connection(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<dto::ConnectionState>), ApiError> {
    use gripsou_core::repo::connection::BeginSync;
    match gripsou_jobs::request_sync(
        pool.clone(),
        &jobs,
        user_id,
        id,
        gripsou_jobs::Trigger::Manual,
    )
    .await?
    {
        BeginSync::Started(state) => {
            tracing::info!(connection_id = %id, "sync requested");
            Ok((
                StatusCode::ACCEPTED,
                Json(dto::ConnectionState::from_row(state)),
            ))
        }
        BeginSync::AlreadySyncing => Err(ApiError::Conflict("connection is already syncing")),
        BeginSync::NotFound => Err(ApiError::NotFound("connection not found")),
        BeginSync::ProviderOff => Err(ApiError::Conflict("the connection's provider is off")),
    }
}

pub async fn sync_all(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
) -> Result<(StatusCode, Json<dto::SyncAllResp>), ApiError> {
    use gripsou_core::repo::connection::BeginSync;
    let ids = gripsou_core::repo::connection::ids_for_user(&pool, user_id).await?;
    let mut started = 0u32;
    for id in ids {
        if let BeginSync::Started(_) = gripsou_jobs::request_sync(
            pool.clone(),
            &jobs,
            user_id,
            id,
            gripsou_jobs::Trigger::Manual,
        )
        .await?
        {
            started += 1;
        }
    }
    tracing::info!(started, "sync requested");
    Ok((StatusCode::ACCEPTED, Json(dto::SyncAllResp { started })))
}

pub async fn enabled_providers(
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    _auth: AuthUser,
) -> Json<Vec<dto::EnabledProvider>> {
    Json(
        jobs.providers()
            .banks()
            .map(dto::EnabledProvider::new)
            .collect(),
    )
}

pub async fn manage_connection(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<
    (
        [(header::HeaderName, &'static str); 1],
        Json<dto::ManageResp>,
    ),
    ApiError,
> {
    let init = match gripsou_jobs::manage_connection(&pool, &jobs, user_id, id).await {
        Ok(init) => init,
        Err(ConnectError::NotFound) => return Err(ApiError::NotFound("connection not found")),
        Err(ConnectError::NoAdapter) => {
            return Err(ApiError::bad_request("connection management unavailable"));
        }
        Err(ConnectError::Db(e)) => return Err(e.into()),
        Err(e) => {
            tracing::warn!(
                connection_id = %id,
                error = %gripsou_core::logs::error_chain(&e),
                "connection management failed"
            );
            return Err(ApiError::BadGateway(
                "Unable to open connection management. Please try again.".into(),
            ));
        }
    };
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(dto::ManageResp {
            redirect_url: init.redirect_url,
        }),
    ))
}

pub async fn init_connection(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
    Json(body): Json<dto::InitConnectionReq>,
) -> Result<(StatusCode, Json<dto::InitConnectionResp>), ApiError> {
    let provider = jobs
        .providers()
        .banks()
        .find(|e| e.key() == body.provider_key)
        .ok_or_else(|| {
            ApiError::BadRequest(format!("provider '{}' is not enabled", body.provider_key))
        })?;
    let (connection_id, init) = gripsou_jobs::init_connection(pool, &jobs, user_id, provider)
        .await
        .map_err(|e| ApiError::internal(gripsou_core::logs::error_chain(&e)))?;
    Ok((
        StatusCode::CREATED,
        Json(dto::InitConnectionResp {
            connection_id: connection_id.to_string(),
            redirect_url: init.redirect_url,
        }),
    ))
}

pub async fn complete_connection(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    AuthUser { user_id, .. }: AuthUser,
    Json(body): Json<dto::CompleteConnectionReq>,
) -> Result<StatusCode, ApiError> {
    let id = body.connection_id;
    match gripsou_jobs::complete_connection(pool, &jobs, user_id, id, &body.params).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(ConnectError::NotFound) => Err(ApiError::NotFound("connection not found")),
        Err(ConnectError::Provider(e)) => {
            tracing::warn!(connection_id = %id, step = "complete", error = %gripsou_core::logs::error_chain(&e), "connect failed");
            Err(ApiError::bad_request(
                "the provider did not complete the connection",
            ))
        }
        Err(e) => Err(ApiError::internal(gripsou_core::logs::error_chain(&e))),
    }
}

pub async fn webhook(
    State(pool): State<PgPool>,
    State(jobs): State<std::sync::Arc<gripsou_jobs::Deps>>,
    Path(provider): Path<String>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> StatusCode {
    use gripsou_jobs::WebhookOutcome;
    let headers = headers
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
        .collect();
    match gripsou_jobs::handle_webhook(pool, &jobs, &provider, uri.path(), headers, body.to_vec())
        .await
    {
        WebhookOutcome::Accepted => StatusCode::OK,
        WebhookOutcome::Unauthorized => StatusCode::UNAUTHORIZED,
        WebhookOutcome::NotFound => StatusCode::NOT_FOUND,
    }
}

pub async fn delete_connection(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    if gripsou_core::repo::connection::delete_connection(&pool, user_id, id).await? {
        tracing::info!(connection_id = %id, "connection deleted");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("connection not found"))
    }
}

pub(crate) fn routes() -> Routes {
    Routes::default()
        .get("/connections", connections)
        .post("/connections/init", init_connection)
        .post("/connections/complete", complete_connection)
        .delete("/connections/{id}", delete_connection)
        .post("/connections/{id}/sync", sync_connection)
        .post("/connections/{id}/manage", manage_connection)
        .post("/sync", sync_all)
        .get("/providers/enabled", enabled_providers)
        .layered(Method::POST, "/webhooks/{provider}", webhook, |route| {
            route.layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        })
}
