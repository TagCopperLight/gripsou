use std::sync::Arc;
use std::time::Instant;

use argon2::password_hash::rand_core::{OsRng, RngCore};
use axum::extract::State;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tokio::sync::Mutex;
use ts_rs::TS;

use crate::auth::client::Client;
use crate::auth::dto::LoginResponse;
use crate::auth::throttle::Throttles;
use crate::auth::{self, invite, password, session};
use crate::error::{ApiError, Json};
use crate::routes::Routes;
use gripsou_core::error::CoreError;
use gripsou_core::repo::user;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_CHARS: usize = 12;
const GROUP_CHARS: usize = 4;

pub struct Setup(Mutex<Option<Vec<u8>>>);

impl Setup {
    pub fn closed() -> Self {
        Setup(Mutex::new(None))
    }

    pub fn open(code: &str) -> Self {
        Setup(Mutex::new(Some(hash_code(code))))
    }
}

pub async fn start(pool: &PgPool) -> Result<Setup, CoreError> {
    if user::any_exists(pool).await? {
        return Ok(Setup::closed());
    }
    let code = new_code();
    println!("gripsou has no account yet. Open it in a browser and enter this setup code:");
    println!("    {code}");
    tracing::info!("setup code printed");
    Ok(Setup::open(&code))
}

fn new_code() -> String {
    let bits = OsRng.next_u64();
    let chars: Vec<char> = (0..CODE_CHARS)
        .map(|i| ALPHABET[((bits >> (5 * i)) & 31) as usize] as char)
        .collect();
    chars
        .chunks(GROUP_CHARS)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

fn normalize(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect()
}

fn hash_code(code: &str) -> Vec<u8> {
    auth::hash_token(&normalize(code))
}

#[derive(Debug, Serialize, TS)]
pub struct SetupStatus {
    pub needed: bool,
}

#[derive(Deserialize, TS)]
pub struct SetupReq {
    pub code: String,
    pub email: String,
    pub name: String,
    pub password: String,
}

pub(crate) fn routes() -> Routes {
    Routes::default()
        .get("/setup", status)
        .post("/setup", create)
}

fn closed() -> ApiError {
    ApiError::NotFound("setup is closed")
}

pub async fn status(
    State(pool): State<PgPool>,
    State(setup): State<Arc<Setup>>,
) -> Result<Json<SetupStatus>, ApiError> {
    let mut slot = setup.0.lock().await;
    if slot.is_some() && user::any_exists(&pool).await? {
        *slot = None;
    }
    Ok(Json(SetupStatus {
        needed: slot.is_some(),
    }))
}

pub async fn create(
    State(pool): State<PgPool>,
    State(setup): State<Arc<Setup>>,
    State(throttles): State<Arc<Throttles>>,
    client: Client,
    Json(body): Json<SetupReq>,
) -> Result<Json<LoginResponse>, ApiError> {
    let (email, name) = invite::new_account_fields(&body.email, &body.name, &body.password)?;
    let mut slot = setup.0.lock().await;
    let expected = slot.as_deref().ok_or_else(closed)?;
    let attempt = throttles.setup(&client.ip, Instant::now())?;
    if !auth::ct_eq(&hash_code(&body.code), expected) {
        tracing::warn!(ip = %client.ip, "setup code refused");
        return Err(ApiError::WrongSetupCode);
    }
    attempt.succeeded();
    let pw_hash = password::hash_async(body.password.clone()).await?;
    let created = user::create_first_admin(&pool, email, name, &pw_hash).await?;
    *slot = None;
    drop(slot);
    let user_id = created.ok_or_else(closed)?;
    tracing::info!(user_id = %user_id, "first admin created");
    let resp = session::issue(&pool, &client, user_id, true).await?;
    Ok(Json(resp))
}
