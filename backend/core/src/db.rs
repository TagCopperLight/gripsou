use crate::error::CoreError;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use uuid::Uuid;

pub type Db = PgPool;

/// Connects to `database_url`, with `password` replacing any password the URL holds.
pub async fn connect(database_url: &str, password: Option<&str>) -> Result<Db, sqlx::Error> {
    let mut options: PgConnectOptions = database_url.parse()?;
    if let Some(password) = password {
        options = options.password(password);
    }
    PgPoolOptions::new()
        .max_connections(25)
        .connect_with(options)
        .await
}

/// A database transaction holding one user's write lock. Only [`lock_user_writes`] makes one.
///
/// The lock serialises everything that writes a user's `transaction` rows or derived history (syncs,
/// budget edits, lot edits). Those paths lock rows in different orders, so without one lock taken
/// first, an edit overlapping a sync can deadlock.
pub struct UserWriteTx<'c> {
    tx: sqlx::Transaction<'c, sqlx::Postgres>,
    user_id: Uuid,
}

impl UserWriteTx<'_> {
    pub fn user_id(&self) -> Uuid {
        self.user_id
    }

    pub async fn commit(self) -> Result<(), CoreError> {
        self.tx.commit().await?;
        Ok(())
    }
}

impl std::ops::Deref for UserWriteTx<'_> {
    type Target = sqlx::PgConnection;
    fn deref(&self) -> &Self::Target {
        &self.tx
    }
}

impl std::ops::DerefMut for UserWriteTx<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.tx
    }
}

/// Must come before any row lock in `tx`.
pub async fn lock_user_writes(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: Uuid,
) -> Result<UserWriteTx<'_>, CoreError> {
    sqlx::query!(
        "select pg_advisory_xact_lock(hashtext($1))",
        user_id.to_string()
    )
    .execute(&mut *tx)
    .await?;
    Ok(UserWriteTx { tx, user_id })
}

pub async fn begin_user_writes(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<UserWriteTx<'static>, CoreError> {
    lock_user_writes(pool.begin().await?, user_id).await
}
