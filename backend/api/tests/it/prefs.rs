use crate::kit::*;
use axum::http::StatusCode;
use gripsou_core::repo::{prefs, user};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn patch_prefs(pool: &PgPool, user_id: Uuid, patch: Value) -> (StatusCode, Value) {
    patch_prefs_with_rate(pool, user_id, patch, Some(Decimal::new(92, 2))).await
}

async fn patch_prefs_with_rate(
    pool: &PgPool,
    user_id: Uuid,
    patch: Value,
    rate: Option<Decimal>,
) -> (StatusCode, Value) {
    let deps = gripsou_jobs::testing::deps();
    deps.set_test_providers(|p| {
        p.with_prices(vec![Box::new(gripsou_core::testkit::FixedRateProvider {
            rate,
        })])
    });
    let app = app_with(
        pool,
        std::sync::Arc::new(deps),
        gripsou_api::setup::Setup::closed(),
    );
    let token = session_token(pool, user_id).await;
    call(&app, "PATCH", "/api/auth/prefs", Some(&token), Some(patch)).await
}

async fn prefs_of(pool: &PgPool, user_id: Uuid) -> prefs::UserPrefs {
    user::profile_by_id(pool, user_id)
        .await
        .unwrap()
        .unwrap()
        .prefs
}

#[gripsou_core::testkit::db_test]
async fn update_prefs_saves_only_the_settings_sent(pool: PgPool) {
    let user_id = seed_user(&pool, "a@t.local").await;
    let (status, updated) = patch_prefs(
        &pool,
        user_id,
        json!({ "uiLanguage": "fr", "currency": "USD" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["prefs"]["uiLanguage"], "fr");
    assert_eq!(updated["prefs"]["currency"], "USD");

    let (status, _) =
        patch_prefs(&pool, user_id, json!({ "timeZone": "America/Los_Angeles" })).await;
    assert_eq!(status, StatusCode::OK);
    let after = prefs_of(&pool, user_id).await;
    assert_eq!(
        (after.display.ui_language.as_str(), after.currency.as_str()),
        ("fr", "USD")
    );
    assert_eq!(after.time_zone, "America/Los_Angeles");
}

#[gripsou_core::testkit::db_test]
async fn a_new_currency_fetches_its_rate_before_saving(pool: PgPool) {
    let user_id = seed_user(&pool, "a@t.local").await;
    let (status, _) = patch_prefs(&pool, user_id, json!({ "currency": "USD" })).await;
    assert_eq!(status, StatusCode::OK);
    let rates: i64 = sqlx::query_scalar(
        "select count(*) from price p join instrument i on i.id = p.instrument_id \
         where i.kind = 'cash' and i.currency = 'USD'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rates, 1);
}

#[gripsou_core::testkit::db_test]
async fn a_currency_with_no_rate_is_refused_and_nothing_saved(pool: PgPool) {
    let user_id = seed_user(&pool, "a@t.local").await;
    let (status, _) = patch_prefs_with_rate(
        &pool,
        user_id,
        json!({ "currency": "USD", "uiLanguage": "fr" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let after = prefs_of(&pool, user_id).await;
    assert_eq!(after.currency, "EUR");
    assert_ne!(after.display.ui_language, "fr");

    let (status, _) = patch_prefs(&pool, user_id, json!({ "currency": "USD" })).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) =
        patch_prefs_with_rate(&pool, user_id, json!({ "currency": "EUR" }), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(prefs_of(&pool, user_id).await.currency, "EUR");
}

#[gripsou_core::testkit::db_test]
async fn two_settings_saved_at_once_both_stick(pool: PgPool) {
    let user_id = seed_user(&pool, "a@t.local").await;
    let ((a, _), (b, _)) = tokio::join!(
        patch_prefs(&pool, user_id, json!({ "currency": "USD" })),
        patch_prefs(&pool, user_id, json!({ "numberDecimals": 0 })),
    );
    assert_eq!((a, b), (StatusCode::OK, StatusCode::OK));
    let after = prefs_of(&pool, user_id).await;
    assert_eq!(
        (after.currency.as_str(), after.display.number_decimals),
        ("USD", 0)
    );
}

#[gripsou_core::testkit::db_test]
async fn update_prefs_rejects_bad_values_without_writing(pool: PgPool) {
    let user_id = seed_user(&pool, "tz@example.com").await;
    let before = prefs_of(&pool, user_id).await;
    let big = format!("data:image/webp;base64,{}", "A".repeat(200 * 1024));
    let bad = [
        json!({ "timeZone": "" }),
        json!({ "timeZone": "Europe/NotAPlace" }),
        json!({ "timeZone": "+02:00" }),
        json!({ "timeZone": "posix/Europe/Paris" }),
        json!({ "currency": "usd" }),
        json!({ "currency": "EURO" }),
        json!({ "currency": null }),
        json!({ "budgetAiThreshold": 40 }),
        json!({ "numberDecimals": "two" }),
        json!({ "avatar": "data:text/html,<script>" }),
        json!({ "avatar": big }),
        json!({ "uiLanguage": "fr", "noSuchPref": true }),
    ];
    for patch in bad {
        let label: String = patch.to_string().chars().take(80).collect();
        let (status, _) = patch_prefs(&pool, user_id, patch).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
    }
    let after = prefs_of(&pool, user_id).await;
    assert_eq!(
        serde_json::to_value(&after).unwrap(),
        serde_json::to_value(&before).unwrap()
    );
}

#[gripsou_core::testkit::db_test]
async fn a_null_removes_the_avatar(pool: PgPool) {
    let user_id = seed_user(&pool, "av@example.com").await;
    let (status, _) = patch_prefs(
        &pool,
        user_id,
        json!({ "avatar": "data:image/webp;base64,UklGRg==" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(prefs_of(&pool, user_id).await.display.avatar.is_some());
    let (status, _) = patch_prefs(&pool, user_id, json!({ "avatar": null })).await;
    assert_eq!(status, StatusCode::OK);
    assert!(prefs_of(&pool, user_id).await.display.avatar.is_none());
}
