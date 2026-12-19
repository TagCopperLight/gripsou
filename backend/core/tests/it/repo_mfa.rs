use gripsou_core::repo::mfa::{
    clear_all, confirm_totp, delete_stale_setups, delete_totp, has_second_factor,
    replace_recovery_codes, reset_for_email, status, totp, upsert_unconfirmed_totp,
    use_recovery_code, use_totp_step,
};
use gripsou_core::testkit::seed_user_email;
use sqlx::PgPool;
use uuid::Uuid;

#[gripsou_core::testkit::db_test]
async fn confirm_with_a_stale_secret_changes_nothing(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    upsert_unconfirmed_totp(&pool, u, "a").await.unwrap();
    upsert_unconfirmed_totp(&pool, u, "b").await.unwrap();
    assert!(!confirm_totp(&pool, u, "a", 1, &codes(3)).await.unwrap());
    let st = status(&pool, u).await.unwrap();
    assert!(!st.totp);
    assert_eq!(st.recovery_remaining, 0);
    assert!(confirm_totp(&pool, u, "b", 1, &codes(3)).await.unwrap());
}

async fn age_setup(pool: &PgPool, user: Uuid, minutes: i32) {
    sqlx::query(
        "update user_totp set created_at = now() - make_interval(mins => $2) \
         where user_id = $1",
    )
    .bind(user)
    .bind(minutes)
    .execute(pool)
    .await
    .unwrap();
}

#[gripsou_core::testkit::db_test]
async fn a_setup_older_than_ten_minutes_cannot_be_confirmed(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    upsert_unconfirmed_totp(&pool, u, "s").await.unwrap();
    assert!(totp(&pool, u).await.unwrap().unwrap().pending);
    age_setup(&pool, u, 11).await;
    assert!(!totp(&pool, u).await.unwrap().unwrap().pending);
    assert!(!confirm_totp(&pool, u, "s", 1, &codes(3)).await.unwrap());
    upsert_unconfirmed_totp(&pool, u, "s").await.unwrap();
    assert!(totp(&pool, u).await.unwrap().unwrap().pending);
    assert!(confirm_totp(&pool, u, "s", 1, &codes(3)).await.unwrap());
    assert!(!totp(&pool, u).await.unwrap().unwrap().pending);
}

#[gripsou_core::testkit::db_test]
async fn the_sweep_drops_only_stale_unconfirmed_setups(pool: PgPool) {
    let stale = seed_user_email(&pool, "a@t.local").await;
    let fresh = seed_user_email(&pool, "b@t.local").await;
    let done = seed_user_email(&pool, "c@t.local").await;
    for u in [stale, fresh, done] {
        upsert_unconfirmed_totp(&pool, u, "s").await.unwrap();
    }
    confirm_totp(&pool, done, "s", 1, &codes(1)).await.unwrap();
    age_setup(&pool, stale, 11).await;
    age_setup(&pool, done, 60).await;
    assert_eq!(delete_stale_setups(&pool).await.unwrap(), 1);
    assert!(totp(&pool, stale).await.unwrap().is_none());
    assert!(totp(&pool, fresh).await.unwrap().is_some());
    assert!(totp(&pool, done).await.unwrap().is_some());
}

#[gripsou_core::testkit::db_test]
async fn delete_discards_a_pending_setup_but_reports_false(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    upsert_unconfirmed_totp(&pool, u, "a").await.unwrap();
    assert!(!delete_totp(&pool, u).await.unwrap());
    assert!(totp(&pool, u).await.unwrap().is_none());
}

fn codes(n: u8) -> Vec<Vec<u8>> {
    (0..n).map(|i| vec![i]).collect()
}

async fn add_passkey(pool: &PgPool, user: Uuid, cred: &[u8]) {
    sqlx::query(
        "insert into user_passkey (user_id, credential_id, passkey, name) \
         values ($1, $2, '{}', 'k')",
    )
    .bind(user)
    .bind(cred)
    .execute(pool)
    .await
    .unwrap();
}

#[gripsou_core::testkit::db_test]
async fn upsert_replaces_unconfirmed_not_confirmed(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    assert!(upsert_unconfirmed_totp(&pool, u, "one").await.unwrap());
    assert!(upsert_unconfirmed_totp(&pool, u, "two").await.unwrap());
    let row = totp(&pool, u).await.unwrap().unwrap();
    assert_eq!(row.secret_enc, "two");
    assert!(!row.confirmed);

    assert!(confirm_totp(&pool, u, "two", 5, &codes(10)).await.unwrap());
    assert!(!upsert_unconfirmed_totp(&pool, u, "three").await.unwrap());
    let row = totp(&pool, u).await.unwrap().unwrap();
    assert_eq!(row.secret_enc, "two");
    assert!(row.confirmed);
    assert_eq!(row.last_used_step, Some(5));
}

#[gripsou_core::testkit::db_test]
async fn confirm_needs_unconfirmed_row(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    assert!(!confirm_totp(&pool, u, "s", 1, &codes(3)).await.unwrap());
    upsert_unconfirmed_totp(&pool, u, "s").await.unwrap();
    assert!(confirm_totp(&pool, u, "s", 1, &codes(3)).await.unwrap());
    assert!(!confirm_totp(&pool, u, "s", 2, &codes(3)).await.unwrap());
}

#[gripsou_core::testkit::db_test]
async fn totp_step_only_moves_forward(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    upsert_unconfirmed_totp(&pool, u, "s").await.unwrap();
    assert!(
        !use_totp_step(&pool, u, 10).await.unwrap(),
        "unconfirmed row never accepts a step"
    );
    confirm_totp(&pool, u, "s", 1, &codes(1)).await.unwrap();
    assert!(use_totp_step(&pool, u, 10).await.unwrap());
    assert!(!use_totp_step(&pool, u, 10).await.unwrap());
    assert!(!use_totp_step(&pool, u, 9).await.unwrap());
    assert!(use_totp_step(&pool, u, 11).await.unwrap());
}

#[gripsou_core::testkit::db_test]
async fn recovery_code_is_single_use(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    replace_recovery_codes(&pool, u, &codes(10)).await.unwrap();
    assert_eq!(
        use_recovery_code(&mut pool.acquire().await.unwrap(), u, &[0])
            .await
            .unwrap(),
        Some(9)
    );
    assert_eq!(
        use_recovery_code(&mut pool.acquire().await.unwrap(), u, &[0])
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        use_recovery_code(&mut pool.acquire().await.unwrap(), u, &[99])
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        use_recovery_code(&mut pool.acquire().await.unwrap(), u, &[1])
            .await
            .unwrap(),
        Some(8)
    );
}

#[gripsou_core::testkit::db_test]
async fn replace_drops_old_codes(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    replace_recovery_codes(&pool, u, &codes(10)).await.unwrap();
    replace_recovery_codes(&pool, u, &[vec![200], vec![201]])
        .await
        .unwrap();
    assert_eq!(
        use_recovery_code(&mut pool.acquire().await.unwrap(), u, &[0])
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        use_recovery_code(&mut pool.acquire().await.unwrap(), u, &[200])
            .await
            .unwrap(),
        Some(1)
    );
}

#[gripsou_core::testkit::db_test]
async fn status_counts(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    let s = status(&pool, u).await.unwrap();
    assert!(!s.totp && s.recovery_remaining == 0 && s.passkeys == 0);
    assert!(!has_second_factor(&s));

    upsert_unconfirmed_totp(&pool, u, "s").await.unwrap();
    assert!(!status(&pool, u).await.unwrap().totp);
    confirm_totp(&pool, u, "s", 1, &codes(10)).await.unwrap();
    use_recovery_code(&mut pool.acquire().await.unwrap(), u, &[0])
        .await
        .unwrap();
    let s = status(&pool, u).await.unwrap();
    assert!(s.totp);
    assert_eq!(s.recovery_remaining, 9);
    assert!(has_second_factor(&s));

    delete_totp(&pool, u).await.unwrap();
    add_passkey(&pool, u, &[7]).await;
    let s = status(&pool, u).await.unwrap();
    assert_eq!(s.passkeys, 1);
    assert!(!has_second_factor(&s), "a passkey alone is not two-factor");
}

#[gripsou_core::testkit::db_test]
async fn delete_totp_removes_codes(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    assert!(!delete_totp(&pool, u).await.unwrap());
    upsert_unconfirmed_totp(&pool, u, "s").await.unwrap();
    confirm_totp(&pool, u, "s", 1, &codes(10)).await.unwrap();
    assert!(delete_totp(&pool, u).await.unwrap());
    assert!(totp(&pool, u).await.unwrap().is_none());
    assert_eq!(status(&pool, u).await.unwrap().recovery_remaining, 0);
}

#[gripsou_core::testkit::db_test]
async fn clear_all_counts_and_isolates(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    let other = seed_user_email(&pool, "b@t.local").await;
    for who in [u, other] {
        upsert_unconfirmed_totp(&pool, who, "s").await.unwrap();
        confirm_totp(&pool, who, "s", 1, &codes(10)).await.unwrap();
    }
    add_passkey(&pool, u, &[1]).await;
    add_passkey(&pool, u, &[2]).await;
    add_passkey(&pool, other, &[3]).await;

    let mut conn = pool.acquire().await.unwrap();
    let cleared = clear_all(&mut conn, u).await.unwrap();
    drop(conn);
    assert_eq!(cleared.totp, 1);
    assert_eq!(cleared.recovery_codes, 10);
    assert_eq!(cleared.passkeys, 2);
    assert!(cleared.any());

    assert!(!has_second_factor(&status(&pool, u).await.unwrap()));
    let s = status(&pool, other).await.unwrap();
    assert!(s.totp);
    assert_eq!(s.recovery_remaining, 10);
    assert_eq!(s.passkeys, 1);

    let mut conn = pool.acquire().await.unwrap();
    assert!(!clear_all(&mut conn, u).await.unwrap().any());
}

#[gripsou_core::testkit::db_test]
async fn reset_for_email_clears_and_signs_out(pool: PgPool) {
    let u = seed_user_email(&pool, "a@t.local").await;
    let other = seed_user_email(&pool, "b@t.local").await;
    for who in [u, other] {
        upsert_unconfirmed_totp(&pool, who, "s").await.unwrap();
        confirm_totp(&pool, who, "s", 1, &codes(3)).await.unwrap();
        sqlx::query(
            "insert into session (user_id, token_hash, remembered, expires_at) \
             values ($1, decode('00','hex') || $1::text::bytea, false, now() + interval '1 day')",
        )
        .bind(who)
        .execute(&pool)
        .await
        .unwrap();
    }
    add_passkey(&pool, u, &[1]).await;

    let (cleared, sessions) = reset_for_email(&pool, "a@t.local").await.unwrap().unwrap();
    assert_eq!(
        (cleared.totp, cleared.recovery_codes, cleared.passkeys),
        (1, 3, 1)
    );
    assert_eq!(sessions, 1);
    assert!(!has_second_factor(&status(&pool, u).await.unwrap()));
    assert!(has_second_factor(&status(&pool, other).await.unwrap()));
    let left: i64 = sqlx::query_scalar("select count(*) from session")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
}

#[gripsou_core::testkit::db_test]
async fn reset_for_email_unknown_is_none(pool: PgPool) {
    assert!(
        reset_for_email(&pool, "nobody@t.local")
            .await
            .unwrap()
            .is_none()
    );
}
