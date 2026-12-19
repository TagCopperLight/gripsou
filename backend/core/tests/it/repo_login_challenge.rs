use gripsou_core::repo::login_challenge::{
    ChallengeKind, consume, create, delete_expired, find_valid,
};
use gripsou_core::testkit::seed_user;
use sqlx::PgPool;

async fn insert_expired(pool: &PgPool, hash: &[u8], kind: ChallengeKind) {
    sqlx::query(
        "insert into login_challenge (token_hash, kind, expires_at) \
         values ($1, $2, now() - interval '1 minute')",
    )
    .bind(hash)
    .bind(kind)
    .execute(pool)
    .await
    .unwrap();
}

#[gripsou_core::testkit::db_test]
async fn find_valid_checks_kind(pool: PgPool) {
    let user = seed_user(&pool).await;
    create(
        &pool,
        &[1],
        Some(user),
        ChallengeKind::Mfa,
        serde_json::json!({"a": 1}),
    )
    .await
    .unwrap();
    let c = find_valid(&pool, &[1], ChallengeKind::Mfa)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(c.user_id, Some(user));
    assert_eq!(c.kind, ChallengeKind::Mfa);
    assert_eq!(c.state, serde_json::json!({"a": 1}));
    assert!(
        find_valid(&pool, &[1], ChallengeKind::Reauth)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        find_valid(&pool, &[2], ChallengeKind::Mfa)
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn consume_is_single_use(pool: PgPool) {
    create(
        &pool,
        &[1],
        None,
        ChallengeKind::PasskeyLogin,
        serde_json::json!({}),
    )
    .await
    .unwrap();
    assert!(
        consume(&pool, &[1], ChallengeKind::Mfa)
            .await
            .unwrap()
            .is_none(),
        "wrong kind must not consume"
    );
    assert!(
        consume(&pool, &[1], ChallengeKind::PasskeyLogin)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        consume(&pool, &[1], ChallengeKind::PasskeyLogin)
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn expired_is_invisible(pool: PgPool) {
    insert_expired(&pool, &[1], ChallengeKind::Mfa).await;
    assert!(
        find_valid(&pool, &[1], ChallengeKind::Mfa)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        consume(&pool, &[1], ChallengeKind::Mfa)
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn delete_expired_removes_only_expired(pool: PgPool) {
    insert_expired(&pool, &[1], ChallengeKind::Mfa).await;
    create(&pool, &[2], None, ChallengeKind::Mfa, serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(delete_expired(&pool).await.unwrap(), 1);
    assert!(
        find_valid(&pool, &[2], ChallengeKind::Mfa)
            .await
            .unwrap()
            .is_some()
    );
}
