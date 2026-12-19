use axum::extract::State;
use gripsou_api::auth::client::Client;
use gripsou_api::auth::dto::{self, LoginReq};
use gripsou_api::auth::login::login;
use gripsou_api::auth::throttle::Throttles;
use gripsou_api::auth::{self, AuthUser, factors};
use gripsou_api::error::ApiError;
use gripsou_api::error::Json;
use gripsou_api::setup::Setup;
use gripsou_core::repo::session;
pub use gripsou_core::repo::user::Role;
use rust_decimal::Decimal;
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

pub fn deps() -> Arc<gripsou_jobs::Deps> {
    Arc::new(gripsou_jobs::testing::deps())
}

pub const PASSWORD: &str = "hunter22";

pub async fn seed_user(pool: &PgPool, email: &str) -> Uuid {
    seed_user_with_password(pool, email, PASSWORD, Role::User).await
}

pub async fn seed_user_with_password(
    pool: &PgPool,
    email: &str,
    password: &str,
    role: Role,
) -> Uuid {
    let hash = auth::password::hash(password).unwrap();
    gripsou_core::testkit::seed_user_as(pool, email, role, &hash).await
}

pub async fn seed_session(pool: &PgPool, user_id: Uuid) -> AuthUser {
    let s = session::create(
        pool,
        user_id,
        &auth::hash_token(&auth::generate_token()),
        None,
        None,
        false,
    )
    .await
    .unwrap();
    AuthUser {
        user_id,
        session_id: s.id,
    }
}

pub async fn sessions(pool: &PgPool, user_id: Uuid) -> i64 {
    sqlx::query_scalar("select count(*) from session where user_id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await
        .unwrap()
}

pub async fn enable_totp(pool: &PgPool, user_id: Uuid) -> (Vec<u8>, Vec<String>) {
    use gripsou_core::repo::mfa;
    let secret = factors::new_totp_secret();
    let enc = gripsou_core::testkit::encryption_key()
        .encrypt(&secret)
        .unwrap();
    assert!(
        mfa::upsert_unconfirmed_totp(pool, user_id, &enc)
            .await
            .unwrap()
    );
    let codes = factors::new_recovery_codes();
    assert!(
        mfa::confirm_totp(pool, user_id, &enc, 0, &codes.hashes)
            .await
            .unwrap()
    );
    (secret, codes.plain)
}

pub fn totp_now(secret: &[u8]) -> String {
    let now = chrono::Utc::now().timestamp() as u64;
    factors::totp_code(secret, factors::current_step(now))
}

pub fn wrong_totp(secret: &[u8]) -> String {
    if totp_now(secret) == "000000" {
        "000001".into()
    } else {
        "000000".into()
    }
}

pub fn throttles() -> Arc<Throttles> {
    Arc::new(Throttles::default())
}

pub fn local() -> Client {
    Client {
        ip: "127.0.0.1".into(),
        user_agent: String::new(),
    }
}

pub async fn login_as(
    pool: &PgPool,
    throttles: &Arc<Throttles>,
    client: Client,
    email: &str,
    pw: &str,
    remember: bool,
) -> Result<Json<dto::LoginOutcome>, ApiError> {
    login(
        State(pool.clone()),
        State(throttles.clone()),
        client,
        Json(LoginReq {
            email: email.into(),
            password: pw.into(),
            remember,
        }),
    )
    .await
}

pub async fn login_outcome(
    pool: &PgPool,
    throttles: &Arc<Throttles>,
    email: &str,
    pw: &str,
    remember: bool,
) -> dto::LoginOutcome {
    login_as(pool, throttles, local(), email, pw, remember)
        .await
        .expect("login ok")
        .0
}

pub async fn reauth_token(pool: &PgPool, a: &AuthUser, password: &str) -> String {
    gripsou_api::auth::mfa::reauth(
        State(pool.clone()),
        State(throttles()),
        local(),
        a.clone(),
        Json(dto::ReauthReq {
            password: password.into(),
        }),
    )
    .await
    .unwrap()
    .0
    .reauth
}

pub async fn seed_admin(pool: &PgPool, email: &str) -> Uuid {
    seed_user_with_password(pool, email, PASSWORD, Role::Admin).await
}

pub async fn login_token(pool: &PgPool, email: &str, pw: &str) -> String {
    match login_outcome(pool, &throttles(), email, pw, false).await {
        dto::LoginOutcome::Session(r) => r.token,
        other => panic!("expected a session, got {other:?}"),
    }
}

pub async fn principal_for(pool: &PgPool, email: &str, pw: &str) -> auth::AuthUser {
    let token = login_token(pool, email, pw).await;
    let session = gripsou_core::repo::session::find_valid_by_hash(pool, &auth::hash_token(&token))
        .await
        .unwrap()
        .unwrap();
    auth::AuthUser {
        user_id: session.user_id,
        session_id: session.id,
    }
}

pub async fn seed_connection(pool: &PgPool, email: &str) -> Uuid {
    let user_id = seed_user(pool, email).await;
    let conn_id = Uuid::new_v4();
    sqlx::query(
        "insert into connection (id, user_id, provider_key, display_name) \
         values ($1, $2, 'powens', 'Test connection')",
    )
    .bind(conn_id)
    .bind(user_id)
    .execute(pool)
    .await
    .unwrap();
    conn_id
}

pub async fn seed_holding(pool: &PgPool, email: &str) -> (Uuid, Uuid) {
    use gripsou_core::dto::{CanonicalAccount, CanonicalHolding, InstrumentRef};
    use gripsou_core::repo::account::upsert_account;
    use gripsou_core::repo::holding::upsert_holding;
    use gripsou_core::repo::instrument::resolve_instrument;

    let conn_id = seed_connection(pool, email).await;
    let user_id = gripsou_core::testkit::owner(pool, conn_id).await;

    let mut conn = pool.acquire().await.unwrap();
    let account = CanonicalAccount {
        external_id: "acct-1".into(),
        name: "PEA".into(),
        type_key: "pea".into(),
        currency: "EUR".into(),
        meta: serde_json::json!({}),
        health: None,
        balance_as_of: None,
    };
    let account_id = upsert_account(&mut conn, conn_id, &account).await.unwrap();
    let instrument = InstrumentRef {
        kind: "equity".into(),
        symbol: Some("PAEEM".into()),
        isin: Some("IE00B5BMR087".into()),
        name: "S&P 500".into(),
        currency: "USD".into(),
    };
    let instrument_id = resolve_instrument(&mut conn, &instrument).await.unwrap();
    let holding = CanonicalHolding {
        account_external_id: "acct-1".into(),
        instrument,
        quantity: Decimal::new(100, 0),
        cost_basis: Decimal::new(1000, 0),
        valuation: Some(Decimal::new(1200, 0)),
    };
    let holding_id = upsert_holding(&mut conn, account_id, instrument_id, &holding)
        .await
        .unwrap();
    (user_id, holding_id)
}

pub struct Owned {
    pub user: Uuid,
    pub account: Uuid,
    pub holding: Uuid,
}

pub async fn seed_owned(pool: &PgPool, email: &str, label: &str) -> Owned {
    let (user, holding) = seed_holding(pool, email).await;
    let account: Uuid = sqlx::query_scalar("select account_id from holding where id = $1")
        .bind(holding)
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query(
        "insert into holding_snapshot (holding_id, as_of, quantity, value) \
         values ($1, current_date, 100, 1200)",
    )
    .bind(holding)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "insert into transaction (account_id, spent_on, type, amount, description) \
         values ($1, current_date, 'deposit', 10, $2)",
    )
    .bind(account)
    .bind(label)
    .execute(pool)
    .await
    .unwrap();
    Owned {
        user,
        account,
        holding,
    }
}

pub async fn can_login(pool: &PgPool, email: &str, pw: &str) -> bool {
    login_as(pool, &throttles(), local(), email, pw, false)
        .await
        .is_ok()
}

pub async fn session_alive(pool: &PgPool, id: Uuid) -> bool {
    sqlx::query_scalar::<_, i64>("select count(*) from session where id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
        == 1
}

pub fn router(
    pool: &PgPool,
    static_dir: &std::path::Path,
    jobs: Arc<gripsou_jobs::Deps>,
    setup: Setup,
) -> axum::Router {
    gripsou_api::router(
        pool.clone(),
        static_dir,
        jobs,
        gripsou_api::Passkeys::parse(Some("https://gripsou.test")).unwrap(),
        setup,
    )
}

pub fn app_with(pool: &PgPool, jobs: Arc<gripsou_jobs::Deps>, setup: Setup) -> axum::Router {
    router(pool, std::path::Path::new("/nonexistent"), jobs, setup)
}

pub fn app(pool: &PgPool) -> axum::Router {
    app_with(pool, deps(), Setup::closed())
}

pub async fn call_as(
    pool: &PgPool,
    user_id: Uuid,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> (axum::http::StatusCode, serde_json::Value) {
    let token = session_token(pool, user_id).await;
    call(&app(pool), method, path, Some(&token), body).await
}

pub fn decimal(v: &serde_json::Value) -> Decimal {
    v.as_str()
        .unwrap_or_else(|| panic!("a decimal string, got {v}"))
        .parse()
        .unwrap()
}

pub async fn call(
    app: &axum::Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<serde_json::Value>,
) -> (axum::http::StatusCode, serde_json::Value) {
    use tower::ServiceExt;
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            40000,
        ))));
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string())),
        None => request.body(axum::body::Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, json)
}

pub async fn session_token(pool: &PgPool, user_id: Uuid) -> String {
    let token = auth::generate_token();
    session::create(pool, user_id, &auth::hash_token(&token), None, None, false)
        .await
        .unwrap();
    token
}
