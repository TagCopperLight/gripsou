use crate::kit::*;
use axum::http::StatusCode;
use chrono::{Duration, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

#[gripsou_core::testkit::db_test]
async fn investment_returns_lists_accounts_with_securities(pool: PgPool) {
    let user_id = seed_admin(&pool, "a@t.local").await;
    let conn_id = Uuid::new_v4();
    sqlx::query(
        "insert into connection (id, user_id, provider_key, display_name) \
         values ($1, $2, 'powens', 'Test')",
    )
    .bind(conn_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();
    let account_id: Uuid = sqlx::query_scalar(
        "insert into account (connection_id, external_id, name, type_key, currency, color) \
         values ($1, 'a1', 'PEA', 'pea', 'EUR', '#4dd0b1') returning id",
    )
    .bind(conn_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let instrument_id: Uuid = sqlx::query_scalar(
        "insert into instrument (kind, symbol, name, currency) \
         values ('equity', 'WLDX', 'World ETF', 'EUR') returning id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let holding_id: Uuid = sqlx::query_scalar(
        "insert into holding (account_id, instrument_id, quantity, cost_basis) \
         values ($1, $2, 2, 200) returning id",
    )
    .bind(account_id)
    .bind(instrument_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let year_ago = chrono::Utc::now().date_naive() - Duration::days(365);
    gripsou_core::testkit::seed_lot(
        &pool,
        holding_id,
        gripsou_core::testkit::Lot::buy(year_ago, Decimal::from(2), Decimal::from(100)),
    )
    .await;

    sqlx::query(
        "insert into holding_snapshot (holding_id, as_of, quantity, value) \
         values ($1, current_date, 2, 220)",
    )
    .bind(holding_id)
    .execute(&pool)
    .await
    .unwrap();

    let token = session_token(&pool, user_id).await;
    let (status, resp) = call(
        &app(&pool),
        "GET",
        "/api/investments/returns",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");

    let accounts = resp["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 1);
    let a = &accounts[0];
    assert_eq!(a["name"], "PEA");
    assert!(a["missing"].as_array().unwrap().is_empty());
    let figure = |f: &Value| f.as_str().map(|s| s.parse::<Decimal>().unwrap());
    assert_eq!(figure(&a["invested"]), Some(Decimal::from(200)));
    assert_eq!(figure(&a["received"]), Some(Decimal::ZERO));
    assert!(!a["since"].is_null());
}

#[gripsou_core::testkit::db_test]
async fn save_lots_writes_signed_amounts(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let token = session_token(&pool, user_id).await;

    let status = save_lots(
        &pool,
        &token,
        holding_id,
        vec![
            add("buy", (2024, 5, 2), "20", "15.617"),
            add("sell", (2024, 6, 2), "5", "18"),
        ],
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let rows: Vec<(String, Decimal, Decimal, Option<String>)> = sqlx::query_as(
        "select side, quantity, unit_price, external_id from lot \
         where holding_id = $1 order by acquired_on",
    )
    .bind(holding_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, "buy");
    assert_eq!(rows[0].1, Decimal::new(20, 0));
    assert_eq!(rows[0].2, Decimal::new(15617, 3));
    assert_eq!(rows[0].3, None, "a manual lot carries no external_id");
    assert_eq!(rows[1].0, "sell");
    assert_eq!(rows[1].1, Decimal::new(5, 0));
    assert_eq!(rows[1].2, Decimal::new(18, 0));
    assert_eq!(rows[1].3, None);
}

#[gripsou_core::testkit::db_test]
async fn save_lots_deletes_a_manual_row(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let token = session_token(&pool, user_id).await;
    save_lots(
        &pool,
        &token,
        holding_id,
        vec![add("buy", (2024, 5, 2), "20", "10")],
        vec![],
    )
    .await;
    let id: Uuid = sqlx::query_scalar("select id from lot where holding_id = $1")
        .bind(holding_id)
        .fetch_one(&pool)
        .await
        .unwrap();

    let status = save_lots(&pool, &token, holding_id, vec![], vec![id]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    assert_eq!(lots_on(&pool, holding_id).await, 0);
}

#[gripsou_core::testkit::db_test]
async fn a_bad_delete_rolls_back_the_adds(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let token = session_token(&pool, user_id).await;

    let status = save_lots(
        &pool,
        &token,
        holding_id,
        vec![add("buy", (2024, 5, 2), "20", "10")],
        vec![Uuid::new_v4()],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert_eq!(
        lots_on(&pool, holding_id).await,
        0,
        "the add must not survive the failed delete"
    );
}

#[gripsou_core::testkit::db_test]
async fn a_provider_row_cannot_be_deleted(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let token = session_token(&pool, user_id).await;
    let id: Uuid = sqlx::query_scalar(
        "insert into lot (holding_id, side, acquired_on, quantity, unit_price, source, external_id) \
         values ($1, 'buy', current_date, 5, 10, 'provider', 'powens-1') returning id",
    )
    .bind(holding_id)
    .fetch_one(&pool)
    .await
    .unwrap();

    let status = save_lots(&pool, &token, holding_id, vec![], vec![id]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert_eq!(lot_exists(&pool, id).await, 1);
}

#[gripsou_core::testkit::db_test]
async fn a_row_from_another_holding_of_the_same_user_cannot_be_deleted(pool: PgPool) {
    let (user_id, holding_a) = seed_holding(&pool, "owner@t.local").await;
    let holding_b = seed_second_holding(&pool, user_id).await;
    let token = session_token(&pool, user_id).await;

    save_lots(
        &pool,
        &token,
        holding_a,
        vec![add("buy", (2024, 5, 2), "20", "10")],
        vec![],
    )
    .await;
    let lot_on_a: Uuid = sqlx::query_scalar("select id from lot where holding_id = $1")
        .bind(holding_a)
        .fetch_one(&pool)
        .await
        .unwrap();

    let status = save_lots(
        &pool,
        &token,
        holding_b,
        vec![add("buy", (2024, 5, 3), "5", "10")],
        vec![lot_on_a],
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a row from a different holding of the same user must not delete"
    );

    assert_eq!(
        lot_exists(&pool, lot_on_a).await,
        1,
        "holding A's row must survive the refused delete"
    );
    assert_eq!(
        lots_on(&pool, holding_b).await,
        0,
        "the add on B must not survive the failed delete"
    );
}

#[gripsou_core::testkit::db_test]
async fn another_users_row_cannot_be_deleted(pool: PgPool) {
    let (owner, owner_holding) = seed_holding(&pool, "owner@t.local").await;
    let (attacker, _) = seed_holding(&pool, "attacker@t.local").await;
    let owner_token = session_token(&pool, owner).await;
    let attacker_token = session_token(&pool, attacker).await;
    save_lots(
        &pool,
        &owner_token,
        owner_holding,
        vec![add("buy", (2024, 5, 2), "20", "10")],
        vec![],
    )
    .await;
    let victim: Uuid = sqlx::query_scalar("select id from lot where holding_id = $1")
        .bind(owner_holding)
        .fetch_one(&pool)
        .await
        .unwrap();

    let status = save_lots(&pool, &attacker_token, owner_holding, vec![], vec![victim]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert_eq!(lot_exists(&pool, victim).await, 1);
}

#[gripsou_core::testkit::db_test]
async fn a_malformed_add_writes_nothing(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let token = session_token(&pool, user_id).await;

    let status = save_lots(
        &pool,
        &token,
        holding_id,
        vec![
            add("buy", (2024, 5, 2), "20", "10"),
            add("buy", (2024, 5, 3), "0", "10"),
        ],
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    assert_eq!(lots_on(&pool, holding_id).await, 0);
}

#[gripsou_core::testkit::db_test]
async fn save_lots_rebuilds_the_derived_history(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let token = session_token(&pool, user_id).await;
    let today = chrono::Utc::now().date_naive();
    gripsou_core::repo::snapshot::stamp_snapshot(
        &mut pool.acquire().await.unwrap(),
        holding_id,
        today,
        Decimal::new(100, 0),
        Decimal::new(1200, 0),
    )
    .await
    .unwrap();

    assert_eq!(
        backfill_rows(&pool, holding_id).await,
        0,
        "nothing derived yet"
    );

    let lot_day = today - Duration::days(3);
    let status = save_lots(
        &pool,
        &token,
        holding_id,
        vec![lot("buy", lot_day, "20", "10")],
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    assert!(
        backfill_rows(&pool, holding_id).await > 0,
        "the lot must rebuild the history now"
    );
}

#[gripsou_core::testkit::db_test]
async fn an_empty_batch_is_a_no_op(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let token = session_token(&pool, user_id).await;
    let status = save_lots(&pool, &token, holding_id, vec![], vec![]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[gripsou_core::testkit::db_test]
async fn holding_lots_refuse_another_users_holding(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let bob = seed_owned(&pool, "bob@t.local", "bob-txn").await;
    let alice_token = session_token(&pool, alice.user).await;
    let bob_token = session_token(&pool, bob.user).await;
    save_lots(
        &pool,
        &alice_token,
        alice.holding,
        vec![add("buy", (2024, 5, 2), "20", "10")],
        vec![],
    )
    .await;
    let path = format!("/api/holdings/{}/lots", alice.holding);
    let app = app(&pool);

    let (status, own) = call(&app, "GET", &path, Some(&alice_token), None).await;
    assert_eq!(status, StatusCode::OK, "owner may list");
    assert_eq!(
        own.as_array().unwrap().len(),
        1,
        "the seeded lot is visible to its owner"
    );

    let (status, _) = call(&app, "GET", &path, Some(&bob_token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "cross-user read must fail");
}

#[gripsou_core::testkit::db_test]
async fn holding_prices_refuse_another_users_holding(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let bob = seed_owned(&pool, "bob@t.local", "bob-txn").await;
    sqlx::query(
        "insert into price (instrument_id, ts, unit_price, currency) \
         select instrument_id, (current_date - 1)::timestamp at time zone 'UTC', 12, 'USD' \
         from holding where id = $1",
    )
    .bind(alice.holding)
    .execute(&pool)
    .await
    .unwrap();
    let path = format!("/api/holdings/{}/prices?range=1mo", alice.holding);
    let app = app(&pool);

    let alice_token = session_token(&pool, alice.user).await;
    let (status, own) = call(&app, "GET", &path, Some(&alice_token), None).await;
    assert_eq!(status, StatusCode::OK, "owner may read");
    assert_eq!(
        own.as_array().unwrap().len(),
        1,
        "the seeded price is visible to its owner"
    );

    let bob_token = session_token(&pool, bob.user).await;
    let (status, _) = call(&app, "GET", &path, Some(&bob_token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "cross-user read must fail");
}

#[gripsou_core::testkit::db_test]
async fn lot_suggestions_refuse_another_users_holding(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let bob = seed_owned(&pool, "bob@t.local", "bob-txn").await;
    let path = format!("/api/holdings/{}/lots/suggestions", alice.holding);
    let app = app(&pool);

    let alice_token = session_token(&pool, alice.user).await;
    let (status, own) = call(&app, "GET", &path, Some(&alice_token), None).await;
    assert_eq!(status, StatusCode::OK, "owner may read");
    assert!(
        own.as_array().unwrap().is_empty(),
        "one snapshot, no jump, nothing to suggest"
    );

    let bob_token = session_token(&pool, bob.user).await;
    let (status, _) = call(&app, "GET", &path, Some(&bob_token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "cross-user read must fail");
}

#[gripsou_core::testkit::db_test]
async fn preview_lots_refuses_another_users_holding(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let bob = seed_owned(&pool, "bob@t.local", "bob-txn").await;
    let alice_token = session_token(&pool, alice.user).await;
    save_lots(
        &pool,
        &alice_token,
        alice.holding,
        vec![add("buy", (2024, 5, 2), "20", "10")],
        vec![],
    )
    .await;

    let bob_token = session_token(&pool, bob.user).await;
    let (status, _) = preview(
        &pool,
        &bob_token,
        alice.holding,
        add("buy", (2024, 5, 2), "1", "1"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "cross-user preview must fail"
    );

    assert_eq!(lots_on(&pool, alice.holding).await, 1);
}

#[gripsou_core::testkit::db_test]
async fn preview_lots_computes_without_writing(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    let token = session_token(&pool, alice.user).await;

    let (status, preview) = preview(
        &pool,
        &token,
        alice.holding,
        add("buy", (2024, 5, 2), "10", "15"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner may preview");
    assert_eq!(decimal(&preview["meanPrice"]), Decimal::new(15, 0));

    assert_eq!(
        lots_on(&pool, alice.holding).await,
        0,
        "a preview must not persist its rows"
    );
}

#[gripsou_core::testkit::db_test]
async fn preview_lots_values_a_foreign_listing_in_the_account_currency(pool: PgPool) {
    use gripsou_core::testkit::{rate_on, seed_cash_instrument};
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let today = gripsou_core::repo::prefs::today(&pool, user_id)
        .await
        .unwrap();
    let usd = seed_cash_instrument(&pool, "USD").await;
    rate_on(&pool, usd, today, Decimal::new(5, 1)).await;
    price_today(&pool, holding_id, today).await;

    let token = session_token(&pool, user_id).await;
    let (status, preview) = preview(
        &pool,
        &token,
        holding_id,
        add("buy", (2024, 5, 2), "10", "10"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(
        decimal(&preview["invested"]) + decimal(&preview["unrealised"]),
        Decimal::new(150, 0)
    );
}

#[gripsou_core::testkit::db_test]
async fn preview_lots_leaves_unrealised_unknown_without_a_rate(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    let today = gripsou_core::repo::prefs::today(&pool, user_id)
        .await
        .unwrap();
    price_today(&pool, holding_id, today).await;

    let token = session_token(&pool, user_id).await;
    let (status, preview) = preview(
        &pool,
        &token,
        holding_id,
        add("buy", (2024, 5, 2), "10", "10"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["unrealised"], Value::Null);
}

#[gripsou_core::testkit::db_test]
async fn preview_lots_also_gives_the_figures_in_the_readers_currency(pool: PgPool) {
    use gripsou_core::testkit::{rate_on, seed_cash_instrument};
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    account_in_usd(&pool, holding_id).await;
    let today = gripsou_core::repo::prefs::today(&pool, user_id)
        .await
        .unwrap();
    let usd = seed_cash_instrument(&pool, "USD").await;
    rate_on(&pool, usd, today, Decimal::new(5, 1)).await;

    let token = session_token(&pool, user_id).await;
    let (status, p) = preview(
        &pool,
        &token,
        holding_id,
        add("buy", (2024, 5, 2), "10", "10"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let r = &p["reporting"];
    assert!(!r.is_null(), "a rate exists today");
    let half = |v: &Value| decimal(v) * Decimal::new(5, 1);
    for figure in ["invested", "meanPrice", "realised"] {
        assert_eq!(decimal(&r[figure]), half(&p[figure]), "{figure}");
    }
}

#[gripsou_core::testkit::db_test]
async fn preview_lots_has_no_reporting_figures_without_a_rate(pool: PgPool) {
    let (user_id, holding_id) = seed_holding(&pool, "owner@t.local").await;
    account_in_usd(&pool, holding_id).await;
    let token = session_token(&pool, user_id).await;
    let (status, p) = preview(
        &pool,
        &token,
        holding_id,
        add("buy", (2024, 5, 2), "10", "10"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["reporting"], Value::Null);
}

#[gripsou_core::testkit::db_test]
async fn holdings_lists_only_own(pool: PgPool) {
    let alice = seed_owned(&pool, "alice@t.local", "alice-txn").await;
    seed_owned(&pool, "bob@t.local", "bob-txn").await;
    let token = session_token(&pool, alice.user).await;

    let (status, list) = call(&app(&pool), "GET", "/api/holdings", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![alice.holding.to_string()]);
}

fn lot(kind: &str, date: NaiveDate, quantity: &str, unit_price: &str) -> Value {
    json!({ "type": kind, "date": date, "quantity": quantity, "unitPrice": unit_price })
}

fn add(kind: &str, day: (i32, u32, u32), quantity: &str, unit_price: &str) -> Value {
    lot(
        kind,
        NaiveDate::from_ymd_opt(day.0, day.1, day.2).unwrap(),
        quantity,
        unit_price,
    )
}

async fn save_lots(
    pool: &PgPool,
    token: &str,
    holding: Uuid,
    adds: Vec<Value>,
    deletes: Vec<Uuid>,
) -> StatusCode {
    call(
        &app(pool),
        "PUT",
        &format!("/api/holdings/{holding}/lots"),
        Some(token),
        Some(json!({ "adds": adds, "deletes": deletes })),
    )
    .await
    .0
}

async fn preview(pool: &PgPool, token: &str, holding: Uuid, row: Value) -> (StatusCode, Value) {
    call(
        &app(pool),
        "POST",
        &format!("/api/holdings/{holding}/lots/preview"),
        Some(token),
        Some(json!({ "rows": [row] })),
    )
    .await
}

async fn lots_on(pool: &PgPool, holding: Uuid) -> i64 {
    sqlx::query_scalar("select count(*) from lot where holding_id = $1")
        .bind(holding)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn lot_exists(pool: &PgPool, id: Uuid) -> i64 {
    sqlx::query_scalar("select count(*) from lot where id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn backfill_rows(pool: &PgPool, holding: Uuid) -> i64 {
    sqlx::query_scalar("select count(*) from holding_backfill where holding_id = $1")
        .bind(holding)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn account_in_usd(pool: &PgPool, holding: Uuid) {
    sqlx::query(
        "update account set currency = 'USD' \
         where id = (select account_id from holding where id = $1)",
    )
    .bind(holding)
    .execute(pool)
    .await
    .unwrap();
}

async fn price_today(pool: &PgPool, holding: Uuid, today: NaiveDate) {
    let instrument: Uuid = sqlx::query_scalar("select instrument_id from holding where id = $1")
        .bind(holding)
        .fetch_one(pool)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    gripsou_core::testkit::insert_price(
        &mut conn,
        instrument,
        today.and_hms_opt(0, 0, 0).unwrap().and_utc(),
        Decimal::new(30, 0),
        "USD",
    )
    .await
    .unwrap();
}

async fn seed_second_holding(pool: &PgPool, user_id: Uuid) -> Uuid {
    use gripsou_core::dto::{CanonicalAccount, CanonicalHolding, InstrumentRef};
    use gripsou_core::repo::account::upsert_account;
    use gripsou_core::repo::holding::upsert_holding;
    use gripsou_core::repo::instrument::resolve_instrument;

    let conn_id: Uuid = sqlx::query_scalar("select id from connection where user_id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await
        .unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let account = CanonicalAccount {
        external_id: "acct-2".into(),
        name: "Livret".into(),
        type_key: "pea".into(),
        currency: "EUR".into(),
        meta: serde_json::json!({}),
        health: None,
        balance_as_of: None,
    };
    let account_id = upsert_account(&mut conn, conn_id, &account).await.unwrap();
    let instrument = InstrumentRef {
        kind: "equity".into(),
        symbol: Some("PAEEM".into()),
        isin: Some("IE00B5BMR087".into()),
        name: "S&P 500".into(),
        currency: "USD".into(),
    };
    let instrument_id = resolve_instrument(&mut conn, &instrument).await.unwrap();
    let holding = CanonicalHolding {
        account_external_id: "acct-2".into(),
        instrument,
        quantity: Decimal::new(100, 0),
        cost_basis: Decimal::new(1000, 0),
        valuation: Some(Decimal::new(1200, 0)),
    };
    upsert_holding(&mut conn, account_id, instrument_id, &holding)
        .await
        .unwrap()
}
