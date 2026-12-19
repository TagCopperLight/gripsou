use uuid::Uuid;

use crate::error::CoreError;

pub const SETUP_TTL_MINUTES: i32 = 10;

pub struct TotpRow {
    pub secret_enc: String,
    pub confirmed: bool,
    pub last_used_step: Option<i64>,
    pub pending: bool,
}

pub async fn totp(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Option<TotpRow>, CoreError> {
    let row = sqlx::query_as!(
        TotpRow,
        r#"select secret_enc, confirmed_at is not null as "confirmed!", last_used_step,
                  (confirmed_at is null
                   and created_at > now() - make_interval(mins => $2)) as "pending!"
           from user_totp where user_id = $1"#,
        user_id,
        SETUP_TTL_MINUTES,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn upsert_unconfirmed_totp(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    secret_enc: &str,
) -> Result<bool, CoreError> {
    let res = sqlx::query!(
        r#"insert into user_totp (user_id, secret_enc) values ($1, $2)
           on conflict (user_id) do update
             set secret_enc = excluded.secret_enc,
                 last_used_step = null,
                 created_at = now()
             where user_totp.confirmed_at is null"#,
        user_id,
        secret_enc,
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected() == 1)
}

pub async fn confirm_totp(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    secret_enc: &str,
    step: i64,
    code_hashes: &[Vec<u8>],
) -> Result<bool, CoreError> {
    let mut tx = pool.begin().await?;
    let res = sqlx::query!(
        r#"update user_totp set confirmed_at = now(), last_used_step = $2
           where user_id = $1 and confirmed_at is null and secret_enc = $3
             and created_at > now() - make_interval(mins => $4)"#,
        user_id,
        step,
        secret_enc,
        SETUP_TTL_MINUTES,
    )
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() != 1 {
        return Ok(false);
    }
    write_codes(&mut tx, user_id, code_hashes).await?;
    tx.commit().await?;
    Ok(true)
}

async fn write_codes(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
    code_hashes: &[Vec<u8>],
) -> Result<(), CoreError> {
    sqlx::query!(
        r#"delete from user_recovery_code where user_id = $1"#,
        user_id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        r#"insert into user_recovery_code (user_id, code_hash)
           select $1, h from unnest($2::bytea[]) as h"#,
        user_id,
        code_hashes,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn delete_stale_setups(pool: &sqlx::PgPool) -> Result<u64, CoreError> {
    let res = sqlx::query!(
        r#"delete from user_totp
           where confirmed_at is null
             and created_at <= now() - make_interval(mins => $1)"#,
        SETUP_TTL_MINUTES,
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn use_totp_step(
    db: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    step: i64,
) -> Result<bool, CoreError> {
    let res = sqlx::query!(
        r#"update user_totp set last_used_step = $2
           where user_id = $1 and confirmed_at is not null
             and (last_used_step is null or last_used_step < $2)"#,
        user_id,
        step,
    )
    .execute(db)
    .await?;
    Ok(res.rows_affected() == 1)
}

pub async fn delete_totp(pool: &sqlx::PgPool, user_id: Uuid) -> Result<bool, CoreError> {
    let mut tx = pool.begin().await?;
    sqlx::query!(
        r#"delete from user_recovery_code where user_id = $1"#,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    let confirmed = sqlx::query_scalar!(
        r#"delete from user_totp where user_id = $1
           returning confirmed_at is not null as "confirmed!""#,
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(confirmed == Some(true))
}

pub async fn replace_recovery_codes(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    code_hashes: &[Vec<u8>],
) -> Result<(), CoreError> {
    let mut tx = pool.begin().await?;
    write_codes(&mut tx, user_id, code_hashes).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn use_recovery_code(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
    code_hash: &[u8],
) -> Result<Option<i64>, CoreError> {
    let res = sqlx::query!(
        r#"update user_recovery_code set used_at = now()
           where id = (select id from user_recovery_code
                       where user_id = $1 and code_hash = $2 and used_at is null
                       limit 1)
             and used_at is null"#,
        user_id,
        code_hash,
    )
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() != 1 {
        return Ok(None);
    }
    let remaining = sqlx::query_scalar!(
        r#"select count(*) as "n!" from user_recovery_code
           where user_id = $1 and used_at is null"#,
        user_id,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(Some(remaining))
}

pub struct Status {
    pub totp: bool,
    pub recovery_remaining: i64,
    pub passkeys: i64,
}

pub async fn status(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Status, CoreError> {
    let row = sqlx::query_as!(
        Status,
        r#"select
             exists (select 1 from user_totp
                     where user_id = $1 and confirmed_at is not null) as "totp!",
             (select count(*) from user_recovery_code
              where user_id = $1 and used_at is null) as "recovery_remaining!",
             (select count(*) from user_passkey where user_id = $1) as "passkeys!""#,
        user_id,
    )
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub fn has_second_factor(s: &Status) -> bool {
    s.totp
}

pub struct Cleared {
    pub totp: u64,
    pub recovery_codes: u64,
    pub passkeys: u64,
}

impl Cleared {
    pub fn any(&self) -> bool {
        self.totp + self.recovery_codes + self.passkeys > 0
    }
}

pub async fn clear_all(conn: &mut sqlx::PgConnection, user_id: Uuid) -> Result<Cleared, CoreError> {
    let totp = sqlx::query!(r#"delete from user_totp where user_id = $1"#, user_id)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    let recovery_codes = sqlx::query!(
        r#"delete from user_recovery_code where user_id = $1"#,
        user_id
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    let passkeys = sqlx::query!(r#"delete from user_passkey where user_id = $1"#, user_id)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Ok(Cleared {
        totp,
        recovery_codes,
        passkeys,
    })
}

pub async fn reset_for_email(
    pool: &sqlx::PgPool,
    email: &str,
) -> Result<Option<(Cleared, u64)>, CoreError> {
    let mut tx = pool.begin().await?;
    let Some(user_id) = sqlx::query_scalar!(r#"select id from users where email = $1"#, email)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Ok(None);
    };
    let cleared = clear_all(&mut tx, user_id).await?;
    let sessions = crate::repo::session::delete_all(&mut *tx, user_id, None).await?;
    tx.commit().await?;
    Ok(Some((cleared, sessions)))
}
