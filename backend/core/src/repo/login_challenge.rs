use uuid::Uuid;

use crate::error::CoreError;
use crate::text_enum::text_enum;

text_enum! {
    pub enum ChallengeKind {
        Mfa = "mfa",
        PasskeyLogin = "passkey_login",
        PasskeyRegister = "passkey_register",
        Reauth = "reauth",
    }
}

pub const TTL_MINUTES: i32 = 5;

pub struct Challenge {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub kind: ChallengeKind,
    pub state: serde_json::Value,
}

pub async fn create(
    pool: &sqlx::PgPool,
    token_hash: &[u8],
    user_id: Option<Uuid>,
    kind: ChallengeKind,
    state: serde_json::Value,
) -> Result<(), CoreError> {
    sqlx::query!(
        r#"insert into login_challenge (token_hash, user_id, kind, state, expires_at)
           values ($1, $2, $3, $4, now() + make_interval(mins => $5))"#,
        token_hash,
        user_id,
        kind as ChallengeKind,
        state,
        TTL_MINUTES,
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_valid(
    pool: &sqlx::PgPool,
    token_hash: &[u8],
    kind: ChallengeKind,
) -> Result<Option<Challenge>, CoreError> {
    let row = sqlx::query_as!(
        Challenge,
        r#"select id, user_id, kind as "kind: ChallengeKind", state
           from login_challenge
           where token_hash = $1 and kind = $2 and expires_at > now()"#,
        token_hash,
        kind as ChallengeKind,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn consume(
    db: impl sqlx::PgExecutor<'_>,
    token_hash: &[u8],
    kind: ChallengeKind,
) -> Result<Option<Challenge>, CoreError> {
    let row = sqlx::query_as!(
        Challenge,
        r#"delete from login_challenge
           where token_hash = $1 and kind = $2 and expires_at > now()
           returning id, user_id, kind as "kind: ChallengeKind", state"#,
        token_hash,
        kind as ChallengeKind,
    )
    .fetch_optional(db)
    .await?;
    Ok(row)
}

pub async fn delete_expired(pool: &sqlx::PgPool) -> Result<u64, CoreError> {
    let res = sqlx::query!(r#"delete from login_challenge where expires_at <= now()"#)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
