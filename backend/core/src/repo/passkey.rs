use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::error::CoreError;

pub struct PasskeyRow {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

pub struct StoredPasskey {
    pub id: Uuid,
    pub passkey: serde_json::Value,
}

pub async fn list(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Vec<PasskeyRow>, CoreError> {
    Ok(sqlx::query_as!(
        PasskeyRow,
        r#"select id, name, created_at, last_used_at from user_passkey
           where user_id = $1 order by created_at desc, id"#,
        user_id,
    )
    .fetch_all(pool)
    .await?)
}

pub async fn stored(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Vec<StoredPasskey>, CoreError> {
    Ok(sqlx::query_as!(
        StoredPasskey,
        r#"select id, passkey from user_passkey where user_id = $1"#,
        user_id,
    )
    .fetch_all(pool)
    .await?)
}

pub async fn credential_ids(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Vec<Vec<u8>>, CoreError> {
    Ok(sqlx::query_scalar!(
        r#"select credential_id from user_passkey where user_id = $1"#,
        user_id,
    )
    .fetch_all(pool)
    .await?)
}

pub async fn find(
    db: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    credential_id: &[u8],
) -> Result<Option<StoredPasskey>, CoreError> {
    Ok(sqlx::query_as!(
        StoredPasskey,
        r#"select id, passkey from user_passkey where user_id = $1 and credential_id = $2"#,
        user_id,
        credential_id,
    )
    .fetch_optional(db)
    .await?)
}

pub async fn insert(
    db: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    credential_id: &[u8],
    passkey: &serde_json::Value,
    name: &str,
) -> Result<Option<PasskeyRow>, CoreError> {
    Ok(sqlx::query_as!(
        PasskeyRow,
        r#"insert into user_passkey (user_id, credential_id, passkey, name)
           values ($1, $2, $3, $4)
           on conflict (credential_id) do nothing
           returning id, name, created_at, last_used_at"#,
        user_id,
        credential_id,
        passkey,
        name,
    )
    .fetch_optional(db)
    .await?)
}

pub async fn record_use(
    db: impl sqlx::PgExecutor<'_>,
    id: Uuid,
    passkey: &serde_json::Value,
) -> Result<(), CoreError> {
    sqlx::query!(
        r#"update user_passkey set passkey = $2, last_used_at = now() where id = $1"#,
        id,
        passkey,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn rename(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    id: Uuid,
    name: &str,
) -> Result<bool, CoreError> {
    let res = sqlx::query!(
        r#"update user_passkey set name = $3 where id = $1 and user_id = $2"#,
        id,
        user_id,
        name,
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected() == 1)
}

pub async fn delete(pool: &sqlx::PgPool, user_id: Uuid, id: Uuid) -> Result<bool, CoreError> {
    let res = sqlx::query!(
        r#"delete from user_passkey where id = $1 and user_id = $2"#,
        id,
        user_id,
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected() == 1)
}
