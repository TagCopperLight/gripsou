use chrono::{Duration, Utc};
use gripsou_core::repo::session::{
    create, delete, delete_expired, find_valid_by_hash, list_for_user, touch,
};
use gripsou_core::testkit::{expire, seed_user};
use sqlx::PgPool;
use uuid::Uuid;

async fn expire_session(pool: &PgPool, id: Uuid) {
    expire(pool, "session", "id = $1", id).await;
}

#[gripsou_core::testkit::db_test]
async fn create_then_find_by_hash(pool: PgPool) {
    let user_id = seed_user(&pool).await;
    let hash = vec![1u8, 2, 3, 4];

    let created = create(&pool, user_id, &hash, Some("UA"), Some("1.2.3.4"), true)
        .await
        .unwrap();
    assert_eq!(created.user_id, user_id);
    assert!(created.remembered);
    assert!(created.expires_at > Utc::now() + Duration::days(29));

    let found = find_valid_by_hash(&pool, &hash).await.unwrap().unwrap();
    assert_eq!(found.id, created.id);
    assert_eq!(found.ip.as_deref(), Some("1.2.3.4"));

    assert!(
        find_valid_by_hash(&pool, &[9u8, 9])
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn expired_session_is_not_found(pool: PgPool) {
    let user_id = seed_user(&pool).await;
    let hash = vec![5u8, 6];
    let s = create(&pool, user_id, &hash, None, None, false)
        .await
        .unwrap();
    assert!(s.expires_at < Utc::now() + Duration::days(1));
    expire_session(&pool, s.id).await;
    assert!(find_valid_by_hash(&pool, &hash).await.unwrap().is_none());
}

#[gripsou_core::testkit::db_test]
async fn touch_extends_remembered_only(pool: PgPool) {
    let user_id = seed_user(&pool).await;
    let soon = |id: Uuid| {
        sqlx::query("update session set expires_at = now() + interval '5 minutes' where id = $1")
            .bind(id)
            .execute(&pool)
    };

    let h1 = vec![1u8];
    let s1 = create(&pool, user_id, &h1, None, None, true).await.unwrap();
    soon(s1.id).await.unwrap();
    touch(&pool, s1.id, true).await.unwrap();
    let after = find_valid_by_hash(&pool, &h1).await.unwrap().unwrap();
    assert!(after.expires_at > Utc::now() + Duration::days(29));

    let h2 = vec![2u8];
    let s2 = create(&pool, user_id, &h2, None, None, false)
        .await
        .unwrap();
    soon(s2.id).await.unwrap();
    touch(&pool, s2.id, false).await.unwrap();
    let after2 = find_valid_by_hash(&pool, &h2).await.unwrap().unwrap();
    assert!(after2.expires_at < Utc::now() + Duration::minutes(6));
}

#[gripsou_core::testkit::db_test]
async fn delete_is_user_scoped(pool: PgPool) {
    let user_id = seed_user(&pool).await;
    let other = seed_user(&pool).await;

    let s = create(&pool, user_id, &[1u8], None, None, false)
        .await
        .unwrap();

    assert!(!delete(&pool, other, s.id).await.unwrap());
    assert!(find_valid_by_hash(&pool, &[1u8]).await.unwrap().is_some());
    assert!(delete(&pool, user_id, s.id).await.unwrap());
    assert!(find_valid_by_hash(&pool, &[1u8]).await.unwrap().is_none());
}

#[gripsou_core::testkit::db_test]
async fn delete_expired_removes_only_expired(pool: PgPool) {
    let user_id = seed_user(&pool).await;
    let old = create(&pool, user_id, &[1u8], None, None, false)
        .await
        .unwrap();
    expire_session(&pool, old.id).await;
    create(&pool, user_id, &[2u8], None, None, false)
        .await
        .unwrap();

    assert_eq!(delete_expired(&pool).await.unwrap(), 1);
    assert_eq!(list_for_user(&pool, user_id).await.unwrap().len(), 1);
}
