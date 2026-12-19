use gripsou_api::cli::reset_two_factor;
use gripsou_core::testkit::seed_user_email;
use sqlx::PgPool;

#[gripsou_core::testkit::db_test]
async fn logs_only_when_something_was_cleared(pool: PgPool) {
    let (_g, mut writer) = gripsou_core::logs::capture(100);
    let plain = seed_user_email(&pool, "plain@t.local").await;
    let with = seed_user_email(&pool, "with@t.local").await;
    gripsou_core::repo::mfa::upsert_unconfirmed_totp(&pool, with, "s")
        .await
        .unwrap();
    assert_eq!(
        reset_two_factor(&pool, Some("plain@t.local".into())).await,
        0
    );
    assert_eq!(
        reset_two_factor(&pool, Some("with@t.local".into())).await,
        0
    );
    assert_eq!(
        reset_two_factor(&pool, Some("none@t.local".into())).await,
        1
    );
    assert_eq!(reset_two_factor(&pool, None).await, 2);
    writer.flush(&pool).await;
    let users: Vec<String> = sqlx::query_scalar(
        "select fields->>'user_id' from log where message = 'second factors cleared'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(users, vec![with.to_string()]);
    assert!(!users.contains(&plain.to_string()));
}
