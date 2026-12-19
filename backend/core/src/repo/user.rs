use uuid::Uuid;

use crate::error::CoreError;
use crate::repo::prefs::{self, UserPrefs};
use crate::text_enum::text_enum;

text_enum! {
    pub enum Role {
        Admin = "admin",
        User = "user",
    }
}

#[derive(Debug)]
pub struct UserCredentials {
    pub id: Uuid,
    pub password_hash: String,
}

pub async fn credentials_by_email(
    pool: &sqlx::PgPool,
    email: &str,
) -> Result<Option<UserCredentials>, CoreError> {
    let row = sqlx::query_as!(
        UserCredentials,
        r#"select id, password_hash from users where email = $1"#,
        email,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn password_hash(
    pool: &sqlx::PgPool,
    user_id: Uuid,
) -> Result<Option<String>, CoreError> {
    let row = sqlx::query_scalar!(r#"select password_hash from users where id = $1"#, user_id,)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

pub async fn any_exists(pool: &sqlx::PgPool) -> Result<bool, CoreError> {
    let exists = sqlx::query_scalar!(r#"select exists (select 1 from users) as "exists!""#)
        .fetch_one(pool)
        .await?;
    Ok(exists)
}

pub async fn create_first_admin(
    pool: &sqlx::PgPool,
    email: &str,
    name: &str,
    password_hash: &str,
) -> Result<Option<Uuid>, CoreError> {
    let id = sqlx::query_scalar!(
        r#"insert into users (email, name, password_hash, role)
           select $1, $2, $3, $4
           where not exists (select 1 from users)
           returning id"#,
        email,
        name,
        password_hash,
        Role::Admin as Role,
    )
    .fetch_optional(pool)
    .await?;
    Ok(id)
}

#[derive(Debug)]
pub struct UserProfile {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub prefs: UserPrefs,
    pub welcome_done: bool,
}

pub async fn role_by_id(pool: &sqlx::PgPool, user_id: Uuid) -> Result<Option<Role>, CoreError> {
    let role = sqlx::query_scalar!(
        r#"select role as "role: Role" from users where id = $1"#,
        user_id,
    )
    .fetch_optional(pool)
    .await?;
    Ok(role)
}

pub async fn profile_by_id(
    pool: &sqlx::PgPool,
    user_id: Uuid,
) -> Result<Option<UserProfile>, CoreError> {
    let Some(row) = sqlx::query!(
        r#"select id, name, email, role as "role: Role",
                  welcomed_at is not null as "welcome_done!",
                  prefs as "prefs!: sqlx::types::Json<prefs::DisplayPrefs>",
                  currency, time_zone, budget_ai_enabled, budget_ai_threshold
           from users where id = $1"#,
        user_id,
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    Ok(Some(UserProfile {
        id: row.id,
        name: row.name,
        email: row.email,
        role: row.role,
        prefs: UserPrefs {
            display: row.prefs.0,
            currency: row.currency,
            time_zone: row.time_zone,
            budget_ai_enabled: row.budget_ai_enabled,
            budget_ai_threshold: row.budget_ai_threshold as u8,
        },
        welcome_done: row.welcome_done,
    }))
}

pub struct UserRow {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub avatar: Option<String>,
}

pub async fn list(pool: &sqlx::PgPool) -> Result<Vec<UserRow>, CoreError> {
    let rows = sqlx::query_as!(
        UserRow,
        r#"
        select id, name, email, role as "role: Role", created_at, prefs->>'avatar' as avatar
        from users
        order by created_at
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Debug, PartialEq, Eq)]
pub enum AdminGuarded {
    Done,
    NotFound,
    LastAdmin,
}

async fn lock_admins(conn: &mut sqlx::PgConnection) -> Result<Vec<Uuid>, CoreError> {
    Ok(sqlx::query_scalar!(
        "select id from users where role = $1 order by id for update",
        Role::Admin as Role,
    )
    .fetch_all(conn)
    .await?)
}

pub async fn set_role(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    role: Role,
) -> Result<AdminGuarded, CoreError> {
    let mut tx = pool.begin().await?;
    if role != Role::Admin && lock_admins(&mut tx).await? == [user_id] {
        return Ok(AdminGuarded::LastAdmin);
    }
    let res = sqlx::query!(
        "update users set role = $2 where id = $1",
        user_id,
        role as Role,
    )
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(AdminGuarded::NotFound);
    }
    tx.commit().await?;
    Ok(AdminGuarded::Done)
}

pub async fn delete_user(pool: &sqlx::PgPool, user_id: Uuid) -> Result<AdminGuarded, CoreError> {
    let mut tx = pool.begin().await?;
    if lock_admins(&mut tx).await? == [user_id] {
        return Ok(AdminGuarded::LastAdmin);
    }
    let res = sqlx::query!(r#"delete from users where id = $1"#, user_id)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() == 0 {
        return Ok(AdminGuarded::NotFound);
    }
    tx.commit().await?;
    Ok(AdminGuarded::Done)
}

pub async fn update_profile(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    name: &str,
    email: &str,
) -> Result<Option<UserProfile>, CoreError> {
    sqlx::query!(
        r#"update users set name = $2, email = $3 where id = $1"#,
        user_id,
        name,
        email,
    )
    .execute(pool)
    .await?;
    profile_by_id(pool, user_id).await
}

pub async fn finish_welcome(pool: &sqlx::PgPool, user_id: Uuid) -> Result<bool, CoreError> {
    let res = sqlx::query!(
        r#"update users set welcomed_at = coalesce(welcomed_at, now()) where id = $1"#,
        user_id,
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected() == 1)
}

pub async fn update_password(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    new_hash: &str,
) -> Result<bool, CoreError> {
    let res = sqlx::query!(
        r#"update users set password_hash = $2 where id = $1"#,
        user_id,
        new_hash,
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected() == 1)
}
