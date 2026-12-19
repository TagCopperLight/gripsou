use crate::error::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use gripsou_core::repo::{passkey as repo, session};
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;
use webauthn_rs::prelude::{
    CredentialID, DiscoverableKey, Passkey, Url, Webauthn, WebauthnBuilder,
};
use webauthn_rs_proto::ResidentKeyRequirement;

use crate::auth::challenge::{self, PasskeyLogin, PasskeyRegister, check_reauth, spend_reauth};
use crate::auth::client::{Client, device_name};
use crate::auth::dto;
use crate::auth::throttle::Throttles;
use crate::auth::{AuthUser, session as sessions};
use crate::error::ApiError;

#[derive(Clone)]
pub struct Passkeys(pub Arc<Webauthn>, Arc<str>);

impl Passkeys {
    pub fn parse(raw: Option<&str>) -> Result<Passkeys, String> {
        let raw = raw
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                "PUBLIC_URL must be set to the address gripsou is opened at \
             (e.g. https://gripsou.example.com, or http://localhost:5173 in dev)"
                    .to_string()
            })?;
        let url =
            Url::parse(raw).map_err(|_| format!("PUBLIC_URL is not a valid address: {raw}"))?;
        let host = match url.host() {
            Some(url::Host::Domain(h)) => h.to_string(),
            Some(_) => return Err("PUBLIC_URL must name a host, not an IP address".into()),
            None => return Err(format!("PUBLIC_URL is not a valid address: {raw}")),
        };
        match url.scheme() {
            "https" => {}
            "http" if host == "localhost" => {}
            _ => {
                return Err(
                    "PUBLIC_URL must start with https:// (http:// only for localhost)".into(),
                );
            }
        }
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            return Err("PUBLIC_URL must be just the address, without a path (e.g. https://gripsou.example.com)".into());
        }
        let public_url = url.origin().ascii_serialization();
        let origin = Url::parse(&public_url)
            .map_err(|_| format!("PUBLIC_URL is not a valid address: {raw}"))?;
        let webauthn = WebauthnBuilder::new(&host, &origin)
            .and_then(|b| b.rp_name("gripsou").build())
            .map_err(|e| format!("PUBLIC_URL can't be used for passkeys: {e}"))?;
        Ok(Passkeys(Arc::new(webauthn), public_url.into()))
    }

    pub fn public_url(&self) -> &str {
        &self.1
    }
}

pub const MAX_NAME_CHARS: usize = 64;

fn not_accepted() -> ApiError {
    ApiError::bad_request("passkey not accepted")
}

fn default_name(client: &Client) -> String {
    client
        .browser()
        .map_or_else(|| "Passkey".to_string(), device_name)
        .chars()
        .take(MAX_NAME_CHARS)
        .collect()
}

pub async fn register_options(
    State(pool): State<PgPool>,
    State(pk): State<Passkeys>,
    AuthUser { user_id, .. }: AuthUser,
    Json(body): Json<dto::FactorSetupReq>,
) -> Result<Json<dto::PasskeyOptions>, ApiError> {
    if let Some(token) = challenge::factor_reauth(&pool, user_id, body.reauth.as_deref()).await? {
        check_reauth(&pool, user_id, token).await?;
    }
    let profile = gripsou_core::repo::user::profile_by_id(&pool, user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let exclude: Vec<CredentialID> = repo::credential_ids(&pool, user_id)
        .await?
        .into_iter()
        .map(CredentialID::from)
        .collect();
    let (mut ccr, reg) =
        pk.0.start_passkey_registration(user_id, &profile.email, &profile.name, Some(exclude))?;
    if let Some(sel) = ccr.public_key.authenticator_selection.as_mut() {
        sel.resident_key = Some(ResidentKeyRequirement::Required);
        sel.require_resident_key = true;
    }
    let token = challenge::issue(&pool, Some(user_id), &PasskeyRegister { reg }).await?;
    Ok(Json(dto::PasskeyOptions {
        challenge: token,
        options: serde_json::to_value(&ccr.public_key)?,
    }))
}

pub async fn register(
    State(pool): State<PgPool>,
    State(pk): State<Passkeys>,
    client: Client,
    AuthUser {
        user_id,
        session_id,
    }: AuthUser,
    Json(body): Json<dto::PasskeyRegisterReq>,
) -> Result<Json<dto::PasskeyInfo>, ApiError> {
    let reauth = challenge::factor_reauth(&pool, user_id, body.reauth.as_deref()).await?;
    let mut tx = pool.begin().await?;
    let ceremony = challenge::consume::<PasskeyRegister>(&mut *tx, &body.challenge)
        .await?
        .filter(|c| c.user_id == Some(user_id))
        .ok_or(ApiError::ChallengeExpired)?;
    if let Some(token) = reauth {
        spend_reauth(&mut *tx, user_id, token).await?;
    }
    let passkey =
        pk.0.finish_passkey_registration(&body.credential, &ceremony.state.reg)
            .map_err(|e| {
                tracing::warn!(user_id = %user_id, reason = %e, "passkey registration failed");
                not_accepted()
            })?;
    let stored = serde_json::to_value(&passkey)?;
    let row = repo::insert(
        &mut *tx,
        user_id,
        passkey.cred_id().as_ref(),
        &stored,
        &default_name(&client),
    )
    .await?
    .ok_or(ApiError::Conflict("passkey already added"))?;
    tx.commit().await?;
    session::delete_all(&pool, user_id, Some(session_id)).await?;
    tracing::info!(user_id = %user_id, "passkey added");
    Ok(Json(row.into()))
}

pub async fn rename(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<dto::RenamePasskeyReq>,
) -> Result<StatusCode, ApiError> {
    let name = body.name.trim();
    let len = name.chars().count();
    if len == 0 || len > MAX_NAME_CHARS {
        return Err(ApiError::bad_request("name must be 1 to 64 characters"));
    }
    if !repo::rename(&pool, user_id, id, name).await? {
        return Err(ApiError::NotFound("passkey not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove(
    State(pool): State<PgPool>,
    AuthUser { user_id, .. }: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    if !repo::delete(&pool, user_id, id).await? {
        return Err(ApiError::NotFound("passkey not found"));
    }
    tracing::info!(user_id = %user_id, "passkey removed");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn sign_in_options(
    State(pool): State<PgPool>,
    State(pk): State<Passkeys>,
    State(throttles): State<Arc<Throttles>>,
    client: Client,
) -> Result<Json<dto::PasskeyOptions>, ApiError> {
    throttles.passkey_options(&client.ip, Instant::now())?;
    let (mut rcr, auth) = pk.0.start_discoverable_authentication()?;
    rcr.mediation = None;
    let token = challenge::issue(&pool, None, &PasskeyLogin { auth }).await?;
    Ok(Json(dto::PasskeyOptions {
        challenge: token,
        options: serde_json::to_value(&rcr.public_key)?,
    }))
}

pub async fn sign_in(
    State(pool): State<PgPool>,
    State(pk): State<Passkeys>,
    State(throttles): State<Arc<Throttles>>,
    client: Client,
    Json(body): Json<dto::PasskeySignInReq>,
) -> Result<Json<dto::LoginResponse>, ApiError> {
    let (ip, user_agent) = (client.ip.as_str(), client.user_agent.as_str());
    let ceremony = challenge::consume::<PasskeyLogin>(&pool, &body.challenge)
        .await?
        .ok_or(ApiError::ChallengeExpired)?;
    let refuse = |reason: &str| {
        tracing::warn!(ip, user_agent, reason, "passkey login failed");
        not_accepted()
    };
    let (user_id, cred_id) =
        pk.0.identify_discoverable_authentication(&body.credential)
            .map_err(|_| refuse("no_user"))?;
    let Some(row) = repo::find(&pool, user_id, cred_id).await? else {
        return Err(refuse("unknown_passkey"));
    };
    let mut passkey: Passkey = serde_json::from_value(row.passkey)?;
    let result =
        pk.0.finish_discoverable_authentication(
            &body.credential,
            ceremony.state.auth,
            &[DiscoverableKey::from(&passkey)],
        )
        .map_err(|_| refuse("invalid"))?;
    passkey.update_credential(&result);
    repo::record_use(&pool, row.id, &serde_json::to_value(&passkey)?).await?;
    throttles.passkey_signed_in(ip);
    let resp = sessions::issue(&pool, &client, user_id, body.remember).await?;
    tracing::info!(user_id = %user_id, ip, user_agent, method = "passkey", "login succeeded");
    Ok(Json(resp))
}
