use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::error::CoreError;

pub const REMEMBERED_DAYS: i32 = 30;
pub const UNREMEMBERED_DAYS: i32 = 1;

pub struct Session {
    pub id: Uuid,
    pub user_id: Uuid,
    pub user_agent: Option<String>,
    pub ip: Option<String>,
    pub remembered: bool,
    pub created_at: DateTime<Utc>,
    pub last_active_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

pub async fn create(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    token_hash: &[u8],
    user_agent: Option<&str>,
    ip: Option<&str>,
    remembered: bool,
) -> Result<Session, CoreError> {
    let days = if remembered {
        REMEMBERED_DAYS
    } else {
        UNREMEMBERED_DAYS
    };
    let row = sqlx::query_as!(
        Session,
        r#"insert into session
             (user_id, token_hash, user_agent, ip, remembered, expires_at)
           values ($1, $2, $3, $4, $5, now() + make_interval(days => $6))
           returning id, user_id, user_agent, ip, remembered,
                     created_at, last_active_at, expires_at"#,
        user_id,
        token_hash,
        user_agent,
        ip,
        remembered,
        days,
    )
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn find_valid_by_hash(
    pool: &sqlx::PgPool,
    token_hash: &[u8],
) -> Result<Option<Session>, CoreError> {
    let row = sqlx::query_as!(
        Session,
        r#"select id, user_id, user_agent, ip, remembered,
                  created_at, last_active_at, expires_at
           from session
           where token_hash = $1 and expires_at > now()"#,
        token_hash,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn touch(
    pool: &sqlx::PgPool,
    session_id: Uuid,
    remembered: bool,
) -> Result<(), CoreError> {
    if remembered {
        sqlx::query!(
            r#"update session
               set last_active_at = now(), expires_at = now() + make_interval(days => $2)
               where id = $1"#,
            session_id,
            REMEMBERED_DAYS,
        )
        .execute(pool)
        .await?;
    } else {
        sqlx::query!(
            r#"update session set last_active_at = now() where id = $1"#,
            session_id,
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn delete(pool: &sqlx::PgPool, user_id: Uuid, id: Uuid) -> Result<bool, CoreError> {
    let res = sqlx::query!(
        r#"delete from session where id = $1 and user_id = $2"#,
        id,
        user_id,
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected() == 1)
}

pub async fn list_for_user(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Vec<Session>, CoreError> {
    let rows = sqlx::query_as!(
        Session,
        r#"select id, user_id, user_agent, ip, remembered,
                  created_at, last_active_at, expires_at
           from session
           where user_id = $1
           order by last_active_at desc"#,
        user_id,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn delete_all(
    db: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    keep: Option<Uuid>,
) -> Result<u64, CoreError> {
    let res = sqlx::query!(
        r#"delete from session where user_id = $1 and id is distinct from $2"#,
        user_id,
        keep,
    )
    .execute(db)
    .await?;
    Ok(res.rows_affected())
}

pub async fn delete_expired(pool: &sqlx::PgPool) -> Result<u64, CoreError> {
    let res = sqlx::query!(r#"delete from session where expires_at <= now()"#)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
