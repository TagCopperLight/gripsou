use crate::kit::*;
use axum::http::StatusCode;
use chrono::{Datelike, Duration, NaiveDate};
use gripsou_core::dto::{CanonicalHolding, InstrumentRef};
use gripsou_core::testkit::{checking_account_in, seed_cash_instrument, stamp_on};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn get(pool: &PgPool, user: Uuid, path: &str) -> (StatusCode, Value) {
    call_as(pool, user, "GET", path, None).await
}

async fn patch(pool: &PgPool, user: Uuid, account: Uuid, body: Value) -> (StatusCode, Value) {
    call_as(
        pool,
        user,
        "PATCH",
        &format!("/api/accounts/{account}"),
        Some(body),
    )
    .await
}

async fn cash_account(pool: &PgPool, connection: Uuid, external_id: &str, currency: &str) -> Uuid {
    use gripsou_core::repo::account::upsert_account;
    use gripsou_core::repo::holding::upsert_holding;
    use gripsou_core::repo::instrument::resolve_instrument;

    let mut conn = pool.acquire().await.unwrap();
    let account_id = upsert_account(
        &mut conn,
        connection,
        &checking_account_in(external_id, currency),
    )
    .await
    .unwrap();
    let holding = CanonicalHolding {
        account_external_id: external_id.into(),
        instrument: InstrumentRef {
            kind: "cash".into(),
            symbol: None,
            isin: None,
            name: currency.into(),
            currency: currency.into(),
        },
        quantity: Decimal::ZERO,
        cost_basis: Decimal::ZERO,
        valuation: None,
    };
    let instrument_id = resolve_instrument(&mut conn, &holding.instrument)
        .await
        .unwrap();
    upsert_holding(&mut conn, account_id, instrument_id, &holding)
        .await
        .unwrap()
}

async fn stamp(pool: &PgPool, holding: Uuid, day: NaiveDate, value: i64) {
    stamp_on(
        pool,
        holding,
        day,
        Decimal::from(value),
        Decimal::from(value),
    )
    .await;
}

async fn account_of(pool: &PgPool, holding: Uuid) -> String {
    sqlx::query_scalar::<_, Uuid>("select account_id from holding where id = $1")
        .bind(holding)
        .fetch_one(pool)
        .await
        .unwrap()
        .to_string()
}

fn millis(day: NaiveDate) -> i64 {
    day.and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

#[gripsou_core::testkit::db_test]
async fn every_account_type_has_a_label(pool: PgPool) {
    let en: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../frontend/src/i18n/en.json"
    )))
    .unwrap();
    let mut labelled: Vec<String> = en["accountTypes"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    labelled.sort();
    let user = seed_user(&pool, "a@t.local").await;
    let (status, seeded) = get(&pool, user, "/api/account-types").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seeded, json!(labelled));
}

#[gripsou_core::testkit::db_test]
async fn update_account_refuses_another_users_account(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let bob = seed_owned(&pool, "bob@t.local", "bob-txn").await;

    let (status, _) = patch(
        &pool,
        bob.user,
        alice.account,
        json!({ "name": "Hijacked", "typeKey": "pea", "color": "#000000" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let name: String = sqlx::query_scalar("select name from account where id = $1")
        .bind(alice.account)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "PEA");
}

#[gripsou_core::testkit::db_test]
async fn update_account_persists_for_owner(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;

    let (status, updated) = patch(
        &pool,
        alice.user,
        alice.account,
        json!({ "name": "Renamed", "typeKey": "pea", "color": "#123456" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "Renamed");
    assert_eq!(updated["typeKey"], "pea");

    let (name, color): (String, Option<String>) =
        sqlx::query_as("select name, color from account where id = $1")
            .bind(alice.account)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(name, "Renamed");
    assert_eq!(color.as_deref(), Some("#123456"));
}

#[gripsou_core::testkit::db_test]
async fn update_account_rejects_unknown_type(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;

    let (status, _) = patch(
        &pool,
        alice.user,
        alice.account,
        json!({ "name": "Renamed", "typeKey": "no-such-type", "color": "#123456" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (name, type_key): (String, String) =
        sqlx::query_as("select name, type_key from account where id = $1")
            .bind(alice.account)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((name.as_str(), type_key.as_str()), ("PEA", "pea"));
}

#[gripsou_core::testkit::db_test]
async fn accounts_lists_only_own(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    seed_owned(&pool, "bob@t.local", "bob-txn").await;

    let (status, list) = get(&pool, alice.user, "/api/accounts").await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![alice.account.to_string()]);
}

#[gripsou_core::testkit::db_test]
async fn accounts_ordered_by_latest_value_desc(pool: PgPool) {
    let (user, connection) = gripsou_core::testkit::seed_user_and_connection(&pool).await;
    let today = gripsou_core::repo::prefs::today(&pool, user).await.unwrap();
    let a = cash_account(&pool, connection, "a", "EUR").await;
    let b = cash_account(&pool, connection, "b", "EUR").await;
    for (holding, first, last) in [(a, 10, 100), (b, 20, 30)] {
        stamp(&pool, holding, today - Duration::days(1), first).await;
        stamp(&pool, holding, today, last).await;
    }

    let (status, resp) = get(&pool, user, "/api/accounts/series?range=7d").await;
    assert_eq!(status, StatusCode::OK);
    let order: Vec<&str> = resp["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        order,
        vec![account_of(&pool, a).await, account_of(&pool, b).await]
    );
}

#[gripsou_core::testkit::db_test]
async fn a_day_without_a_rate_is_a_gap_and_left_out_of_the_gain(pool: PgPool) {
    let (user, connection) = gripsou_core::testkit::seed_user_and_connection(&pool).await;
    let today = gripsou_core::repo::prefs::today(&pool, user).await.unwrap();
    sqlx::query("update users set currency = 'USD' where id = $1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let cash = cash_account(&pool, connection, "eur", "EUR").await;
    let rate = seed_cash_instrument(&pool, "USD").await;
    gripsou_core::testkit::rate_on(&pool, rate, today - Duration::days(1), Decimal::ONE).await;
    stamp(&pool, cash, today - Duration::days(2), 999).await;
    stamp(&pool, cash, today - Duration::days(1), 100).await;
    stamp(&pool, cash, today, 150).await;

    let (status, resp) = get(&pool, user, "/api/dashboard/net-worth?range=7d").await;
    assert_eq!(status, StatusCode::OK);
    let points = resp["points"].as_array().unwrap();
    assert_eq!(points[0]["t"], millis(today - Duration::days(2)));
    assert_eq!(points[0]["netWorth"], Value::Null);
    assert_eq!(decimal(&resp["summary"]["gainAbs"]), Decimal::from(50));
    assert_eq!(decimal(&resp["summary"]["gainPct"]), Decimal::new(5, 1));
}

#[gripsou_core::testkit::db_test]
async fn calendar_range_uses_the_readers_local_day(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    sqlx::query("update users set time_zone = 'Pacific/Kiritimati' where id = $1")
        .bind(alice.user)
        .execute(&pool)
        .await
        .unwrap();
    let today = gripsou_core::repo::prefs::today(&pool, alice.user)
        .await
        .unwrap();
    stamp(&pool, alice.holding, today - Duration::days(400), 1200).await;
    let year_start = NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap();

    for (range, from) in [("ytd", year_start), ("7d", today - Duration::days(7))] {
        let (status, resp) = get(
            &pool,
            alice.user,
            &format!("/api/dashboard/net-worth?range={range}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{range}");
        let points = resp["points"].as_array().unwrap();
        assert_eq!(points[0]["t"], millis(from), "{range}");
        assert_eq!(points.last().unwrap()["t"], millis(today), "{range}");
    }
}
