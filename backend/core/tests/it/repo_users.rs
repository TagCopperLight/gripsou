use gripsou_core::error::CoreError;
use gripsou_core::repo::prefs;
use gripsou_core::repo::user::{
    Role, credentials_by_email, password_hash, profile_by_id, update_password, update_profile,
};
use sqlx::PgPool;
use uuid::Uuid;

#[gripsou_core::testkit::db_test]
async fn lists_users_oldest_first(pool: PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "insert into users (email, name, password_hash, role, created_at) \
         values ('admin@t.local','Admin','x','admin', now() - interval '10 days')",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "insert into users (email, name, password_hash, role, created_at) \
         values ('m1@t.local','Member One','x','user', now() - interval '5 days')",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "insert into users (email, name, password_hash, role, created_at) \
         values ('m2@t.local','Member Two','x','user', now() - interval '1 day')",
    )
    .execute(&pool)
    .await?;

    let users = gripsou_core::repo::user::list(&pool).await?;
    assert_eq!(users.len(), 3, "all three users returned");
    assert_eq!(users[0].email, "admin@t.local", "oldest (admin) first");
    assert_eq!(users[0].role, Role::Admin);
    assert_eq!(users[2].email, "m2@t.local", "newest last");
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn welcome_starts_pending_and_finishing_is_idempotent(pool: PgPool) -> anyhow::Result<()> {
    let id = gripsou_core::testkit::seed_user(&pool).await;

    let profile = gripsou_core::repo::user::profile_by_id(&pool, id)
        .await?
        .unwrap();
    assert!(
        !profile.welcome_done,
        "a new account has not seen the welcome yet"
    );

    assert!(gripsou_core::repo::user::finish_welcome(&pool, id).await?);
    let first: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("select welcomed_at from users where id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await?;
    assert!(
        gripsou_core::repo::user::profile_by_id(&pool, id)
            .await?
            .unwrap()
            .welcome_done
    );

    assert!(gripsou_core::repo::user::finish_welcome(&pool, id).await?);
    let second: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("select welcomed_at from users where id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(first, second, "finishing twice keeps the first date");

    assert!(!gripsou_core::repo::user::finish_welcome(&pool, uuid::Uuid::new_v4()).await?);
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn the_last_two_admins_removed_at_once_leave_one(pool: PgPool) -> anyhow::Result<()> {
    use gripsou_core::repo::user::{AdminGuarded, delete_user, set_role};
    use gripsou_core::testkit::seed_user_as;
    let admins = || async {
        sqlx::query_scalar::<_, i64>("select count(*) from users where role = 'admin'")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let a = seed_user_as(&pool, "a@t.local", Role::Admin, "x").await;

    for removal in ["delete", "demote"] {
        let other = seed_user_as(&pool, &format!("{removal}@t.local"), Role::Admin, "x").await;
        let mut first = pool.begin().await?;
        sqlx::query("delete from users where id = $1")
            .bind(other)
            .execute(&mut *first)
            .await?;
        let second = tokio::spawn({
            let pool = pool.clone();
            async move {
                match removal {
                    "delete" => delete_user(&pool, a).await,
                    _ => set_role(&pool, a, Role::User).await,
                }
            }
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(
            !second.is_finished(),
            "{removal} waits for the first removal"
        );
        first.commit().await?;
        assert_eq!(second.await??, AdminGuarded::LastAdmin, "{removal}");
        assert_eq!(admins().await, 1, "{removal}");
    }
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn lookup_update_roundtrip(pool: PgPool) -> anyhow::Result<()> {
    let id = gripsou_core::testkit::seed_user_as(&pool, "a@t.local", Role::Admin, "hash-1").await;

    let creds = credentials_by_email(&pool, "a@t.local").await?.unwrap();
    assert_eq!(creds.id, id);
    assert_eq!(creds.password_hash, "hash-1");

    assert!(
        credentials_by_email(&pool, "missing@t.local")
            .await?
            .is_none()
    );

    assert!(update_password(&pool, id, "hash-2").await?);
    assert_eq!(password_hash(&pool, id).await?.unwrap(), "hash-2");
    assert!(!update_password(&pool, Uuid::new_v4(), "x").await?);
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn profile_returns_default_prefs_for_empty_jsonb(pool: PgPool) -> anyhow::Result<()> {
    let id = gripsou_core::testkit::seed_user_as(&pool, "p@t.local", Role::User, "hash").await;

    let profile = profile_by_id(&pool, id).await?.unwrap();
    assert_eq!(profile.prefs.display.ui_language, "en");
    assert_eq!(profile.prefs.currency, "EUR");
    assert_eq!(profile.prefs.time_zone, "Europe/Paris");
    assert_eq!(
        profile.prefs.budget_ai_threshold,
        prefs::DEFAULT_BUDGET_AI_THRESHOLD
    );
    assert_eq!(profile.prefs.display.number_decimal_sep, ",");
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn update_profile_roundtrip_and_conflict(pool: PgPool) -> anyhow::Result<()> {
    let id = gripsou_core::testkit::seed_user_as(&pool, "a@t.local", Role::Admin, "hash").await;
    gripsou_core::testkit::seed_user_email(&pool, "taken@t.local").await;

    let updated = update_profile(&pool, id, "Annie", "annie@t.local")
        .await?
        .unwrap();
    assert_eq!(updated.name, "Annie");
    assert_eq!(updated.email, "annie@t.local");
    let reread = profile_by_id(&pool, id).await?.unwrap();
    assert_eq!(reread.email, "annie@t.local");

    assert!(
        update_profile(&pool, Uuid::new_v4(), "X", "x@t.local")
            .await?
            .is_none()
    );

    let err = update_profile(&pool, id, "Annie", "taken@t.local")
        .await
        .unwrap_err();
    let CoreError::Db(sqlx::Error::Database(db)) = err else {
        panic!("expected a database error, got {err:?}");
    };
    assert!(db.is_unique_violation());
    Ok(())
}
