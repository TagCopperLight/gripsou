use gripsou_core::repo::invite_token::{
    TokenKind, create, find_valid, redeem_invite, redeem_reset,
};
use gripsou_core::repo::user::Role;
use sqlx::PgPool;
use uuid::Uuid;

async fn expire_token(pool: &PgPool, token: &str) {
    gripsou_core::testkit::expire(pool, "invite_token", "token = $1", token.to_string()).await;
}

async fn seed_admin(pool: &PgPool) -> Uuid {
    gripsou_core::testkit::seed_user_as(pool, "a@t.local", Role::Admin, "x").await
}

#[gripsou_core::testkit::db_test]
async fn find_valid_returns_unused_unexpired(pool: PgPool) {
    let admin = seed_admin(&pool).await;
    let user = gripsou_core::testkit::seed_user_email(&pool, "u@t.local").await;
    create(&pool, TokenKind::Reset, Some(user), admin, "tok-ok")
        .await
        .unwrap();
    let found = find_valid(&pool, "tok-ok").await.unwrap().unwrap();
    assert_eq!(found.token_type, TokenKind::Reset);
    assert_eq!(found.email.as_deref(), Some("u@t.local"));

    assert!(find_valid(&pool, "nope").await.unwrap().is_none());
    create(&pool, TokenKind::Invite, None, admin, "tok-exp")
        .await
        .unwrap();
    expire_token(&pool, "tok-exp").await;
    assert!(find_valid(&pool, "tok-exp").await.unwrap().is_none());
    sqlx::query("update invite_token set used_at = now() where token = 'tok-ok'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(find_valid(&pool, "tok-ok").await.unwrap().is_none());
}

#[gripsou_core::testkit::db_test]
async fn redeem_invite_expired_token_is_none(pool: PgPool) {
    let admin = seed_admin(&pool).await;
    create(&pool, TokenKind::Invite, None, admin, "inv-3")
        .await
        .unwrap();
    expire_token(&pool, "inv-3").await;
    assert!(
        redeem_invite(&pool, "inv-3", "x@t.local", "X", "pw")
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn redeem_reset_clears_second_factors_of_that_user_only(pool: PgPool) {
    let admin = seed_admin(&pool).await;
    let other = gripsou_core::testkit::seed_user_email(&pool, "b@t.local").await;
    for (who, cred) in [(admin, 1_u8), (other, 2_u8)] {
        gripsou_core::repo::mfa::upsert_unconfirmed_totp(&pool, who, "s")
            .await
            .unwrap();
        gripsou_core::repo::mfa::confirm_totp(&pool, who, "s", 1, &[vec![cred], vec![cred + 10]])
            .await
            .unwrap();
        sqlx::query(
            "insert into user_passkey (user_id, credential_id, passkey, name) \
             values ($1, $2, '{}', 'k')",
        )
        .bind(who)
        .bind(vec![cred])
        .execute(&pool)
        .await
        .unwrap();
    }
    create(&pool, TokenKind::Reset, Some(admin), admin, "rst-2")
        .await
        .unwrap();

    let (_, cleared) = redeem_reset(&pool, "rst-2", "new-hash")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cleared.totp, 1);
    assert_eq!(cleared.recovery_codes, 2);
    assert_eq!(cleared.passkeys, 1);

    let mine = gripsou_core::repo::mfa::status(&pool, admin).await.unwrap();
    assert!(!gripsou_core::repo::mfa::has_second_factor(&mine));
    let theirs = gripsou_core::repo::mfa::status(&pool, other).await.unwrap();
    assert!(theirs.totp && theirs.passkeys == 1);
    assert_eq!(theirs.recovery_remaining, 2);
}

#[gripsou_core::testkit::db_test]
async fn redeem_reset_follows_the_user_through_an_email_change(pool: PgPool) {
    let admin = seed_admin(&pool).await;
    let user = gripsou_core::testkit::seed_user_email(&pool, "old@t.local").await;
    create(&pool, TokenKind::Reset, Some(user), admin, "rst-3")
        .await
        .unwrap();
    sqlx::query("update users set email = 'new@t.local' where id = $1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let other = gripsou_core::testkit::seed_user_email(&pool, "old@t.local").await;

    let found = find_valid(&pool, "rst-3").await.unwrap().unwrap();
    assert_eq!(found.email.as_deref(), Some("new@t.local"));
    let (reset, _) = redeem_reset(&pool, "rst-3", "new-hash")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reset, user);
    let hash = |id: Uuid| {
        sqlx::query_scalar::<_, String>("select password_hash from users where id = $1")
            .bind(id)
            .fetch_one(&pool)
    };
    assert_eq!(hash(user).await.unwrap(), "new-hash");
    assert_ne!(hash(other).await.unwrap(), "new-hash");
}
