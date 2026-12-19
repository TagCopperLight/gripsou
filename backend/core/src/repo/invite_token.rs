use uuid::Uuid;

use crate::repo::mfa::{self, Cleared};
use crate::repo::user::Role;

use crate::error::CoreError;
use crate::text_enum::text_enum;

text_enum! {
    pub enum TokenKind {
        Invite = "invite",
        Reset = "reset",
    }
}

pub const TTL_HOURS: i32 = 24;

pub struct ValidToken {
    pub token_type: TokenKind,
    pub email: Option<String>,
}

pub async fn find_valid(
    pool: &sqlx::PgPool,
    token_hash: &str,
) -> Result<Option<ValidToken>, CoreError> {
    let row = sqlx::query_as!(
        ValidToken,
        r#"select t.type as "token_type!: TokenKind", u.email as "email?"
             from invite_token t
             left join users u on u.id = t.user_id
            where t.token = $1 and t.used_at is null and t.expires_at > now()"#,
        token_hash,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn redeem_invite(
    pool: &sqlx::PgPool,
    token_hash: &str,
    email: &str,
    name: &str,
    password_hash: &str,
) -> Result<Option<Uuid>, CoreError> {
    let mut tx = pool.begin().await?;
    let valid = sqlx::query_scalar!(
        r#"select 1 from invite_token
            where token = $1 and type = $2
              and used_at is null and expires_at > now()
            for update"#,
        token_hash,
        TokenKind::Invite as TokenKind,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if valid.is_none() {
        return Ok(None);
    }
    let user_id = sqlx::query_scalar!(
        r#"insert into users (email, name, password_hash, role)
           values ($1, $2, $3, $4) returning id"#,
        email,
        name,
        password_hash,
        Role::User as Role,
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "update invite_token set used_at = now() where token = $1",
        token_hash,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(user_id))
}

pub async fn redeem_reset(
    pool: &sqlx::PgPool,
    token_hash: &str,
    password_hash: &str,
) -> Result<Option<(Uuid, Cleared)>, CoreError> {
    let mut tx = pool.begin().await?;
    let user_id = sqlx::query_scalar!(
        r#"select user_id as "user_id!" from invite_token
            where token = $1 and type = $2
              and used_at is null and expires_at > now()
            for update"#,
        token_hash,
        TokenKind::Reset as TokenKind,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(user_id) = user_id else {
        return Ok(None);
    };
    sqlx::query!(
        "update users set password_hash = $2 where id = $1",
        user_id,
        password_hash,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "update invite_token set used_at = now() where token = $1",
        token_hash,
    )
    .execute(&mut *tx)
    .await?;
    crate::repo::session::delete_all(&mut *tx, user_id, None).await?;
    let cleared = mfa::clear_all(&mut tx, user_id).await?;
    tx.commit().await?;
    Ok(Some((user_id, cleared)))
}

pub async fn create(
    pool: &sqlx::PgPool,
    kind: TokenKind,
    user_id: Option<Uuid>,
    created_by: Uuid,
    token: &str,
) -> Result<(), CoreError> {
    sqlx::query!(
        r#"insert into invite_token (token, type, user_id, created_by, expires_at)
           values ($1, $2, $3, $4, now() + make_interval(hours => $5))"#,
        token,
        kind as TokenKind,
        user_id,
        created_by,
        TTL_HOURS,
    )
    .execute(pool)
    .await?;
    Ok(())
}
