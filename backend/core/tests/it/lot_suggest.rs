use gripsou_core::repo::lot::LotSide;
use gripsou_core::testkit::{self, Lot};

use chrono::NaiveDate;
use gripsou_core::repo::account::upsert_account;
use gripsou_core::repo::lot_suggest::{Candidate, Jump, Suggestion, pick, suggest_lots};
use gripsou_core::repo::transaction::upsert_transaction;
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

fn dec(s: &str) -> Decimal {
    s.parse().unwrap()
}
fn oct(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, d).unwrap()
}

struct Fx {
    user: Uuid,
    account: Uuid,
    holding: Uuid,
}

async fn fixture(pool: &PgPool, held: &str) -> Fx {
    let (user, conn_id) = testkit::seed_user_and_connection(pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let account = upsert_account(&mut conn, conn_id, &testkit::checking_account("acct-1"))
        .await
        .unwrap();
    let holding = testkit::seed_equity_holding(pool, account, "ETF1", dec(held)).await;
    let instrument: Uuid = sqlx::query_scalar("select instrument_id from holding where id = $1")
        .bind(holding)
        .fetch_one(pool)
        .await
        .unwrap();
    for d in 1..=15 {
        testkit::insert_price_on(
            pool,
            instrument,
            oct(d).and_hms_opt(0, 0, 0).unwrap().and_utc(),
            dec("6.36"),
        )
        .await;
    }
    Fx {
        user,
        account,
        holding,
    }
}

async fn snap(pool: &PgPool, holding: Uuid, d: u32, qty: &str) {
    testkit::stamp_on(pool, holding, oct(d), dec(qty), Decimal::ZERO).await;
}

async fn txn(pool: &PgPool, account: Uuid, id: &str, kind: &str, amount: &str, d: u32) {
    let mut conn = pool.acquire().await.unwrap();
    upsert_transaction(
        &mut conn,
        account,
        &testkit::txn("acct-1", id, kind, dec(amount)).on(oct(d)),
    )
    .await
    .unwrap();
}

async fn lot(pool: &PgPool, holding: Uuid, side: &'static str, on: NaiveDate, qty: &str) {
    let lot = Lot {
        side: LotSide::parse(side).unwrap(),
        ..Lot::buy(on, dec(qty), Decimal::from(5))
    };
    testkit::seed_lot(pool, holding, lot).await;
}

async fn bought_23(pool: &PgPool) -> Fx {
    let fx = fixture(pool, "83").await;
    lot(
        pool,
        fx.holding,
        "buy",
        NaiveDate::from_ymd_opt(2025, 6, 4).unwrap(),
        "60",
    )
    .await;
    snap(pool, fx.holding, 4, "60").await;
    snap(pool, fx.holding, 8, "83").await;
    fx
}

#[gripsou_core::testkit::db_test]
async fn a_rise_with_one_matching_buy_is_suggested(pool: PgPool) {
    let fx = bought_23(&pool).await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 8).await;

    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].side, LotSide::Buy);
    assert_eq!(got[0].date, oct(8));
    assert_eq!(got[0].quantity, dec("23"));
    assert_eq!(got[0].unit_price, dec("6.35521739"));
    assert_eq!(got[0].fee, Decimal::ZERO);
}

#[gripsou_core::testkit::db_test]
async fn an_amount_six_percent_off_is_not_a_candidate(pool: PgPool) {
    let fx = bought_23(&pool).await;
    txn(&pool, fx.account, "t1", "buy", "-155.10", 8).await;
    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert!(got.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn a_transaction_outside_the_window_is_not_a_candidate(pool: PgPool) {
    let fx = bought_23(&pool).await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 12).await;
    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert!(got.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn the_wording_and_the_sign_do_not_matter(pool: PgPool) {
    let fx = bought_23(&pool).await;
    txn(&pool, fx.account, "t1", "sell", "146.17", 7).await;
    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].side, LotSide::Buy);
    assert_eq!(got[0].date, oct(7));
}

#[gripsou_core::testkit::db_test]
async fn two_matching_transactions_suggest_nothing(pool: PgPool) {
    let fx = bought_23(&pool).await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 8).await;
    txn(&pool, fx.account, "t2", "buy", "-146.00", 9).await;
    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert!(got.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn a_lot_of_the_same_side_in_the_window_covers_the_jump(pool: PgPool) {
    let fx = bought_23(&pool).await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 8).await;
    lot(&pool, fx.holding, "buy", oct(7), "22").await;
    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert!(got.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn a_new_holding_on_a_watched_account_rises_from_zero(pool: PgPool) {
    let fx = fixture(&pool, "23").await;
    let other = testkit::seed_equity_holding(&pool, fx.account, "ETF2", dec("1")).await;
    snap(&pool, other, 4, "1").await;
    snap(&pool, fx.holding, 8, "23").await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 8).await;

    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].quantity, dec("23"));
}

#[gripsou_core::testkit::db_test]
async fn a_holding_on_a_freshly_connected_account_gets_nothing(pool: PgPool) {
    let fx = fixture(&pool, "23").await;
    snap(&pool, fx.holding, 8, "23").await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 8).await;
    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert!(got.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn a_sale_down_to_zero_is_suggested(pool: PgPool) {
    let fx = fixture(&pool, "0").await;
    lot(
        &pool,
        fx.holding,
        "buy",
        NaiveDate::from_ymd_opt(2025, 6, 4).unwrap(),
        "10",
    )
    .await;
    snap(&pool, fx.holding, 4, "10").await;
    snap(&pool, fx.holding, 8, "0").await;
    txn(&pool, fx.account, "t1", "sell", "63.60", 8).await;

    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].side, LotSide::Sell);
    assert_eq!(got[0].quantity, dec("10"));
    assert_eq!(got[0].unit_price, dec("6.36"));
}

#[gripsou_core::testkit::db_test]
async fn a_fully_explained_holding_gets_nothing(pool: PgPool) {
    let fx = bought_23(&pool).await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 8).await;
    lot(
        &pool,
        fx.holding,
        "buy",
        NaiveDate::from_ymd_opt(2025, 7, 1).unwrap(),
        "23",
    )
    .await;
    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert!(got.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn another_users_holding_is_not_found(pool: PgPool) {
    let fx = bought_23(&pool).await;
    let (stranger, _) = testkit::seed_user_and_connection(&pool).await;
    assert!(matches!(
        suggest_lots(&pool, stranger, fx.holding).await,
        Err(gripsou_core::error::CoreError::NotFound(_))
    ));
}

#[gripsou_core::testkit::db_test]
async fn a_covered_jump_still_claims_its_transaction(pool: PgPool) {
    let fx = bought_23(&pool).await;
    lot(&pool, fx.holding, "buy", oct(8), "22").await;
    let other = testkit::seed_equity_holding(&pool, fx.account, "ETF2", dec("33")).await;
    let instrument: Uuid = sqlx::query_scalar("select instrument_id from holding where id = $1")
        .bind(other)
        .fetch_one(&pool)
        .await
        .unwrap();
    for d in 1..=15 {
        testkit::insert_price_on(
            &pool,
            instrument,
            oct(d).and_hms_opt(0, 0, 0).unwrap().and_utc(),
            dec("6.36"),
        )
        .await;
    }
    lot(
        &pool,
        other,
        "buy",
        NaiveDate::from_ymd_opt(2025, 6, 4).unwrap(),
        "10",
    )
    .await;
    snap(&pool, other, 4, "10").await;
    snap(&pool, other, 8, "33").await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 8).await;

    let got = suggest_lots(&pool, fx.user, other).await.unwrap();
    assert!(got.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn a_long_sync_gap_widens_the_window_backwards(pool: PgPool) {
    let fx = fixture(&pool, "83").await;
    lot(
        &pool,
        fx.holding,
        "buy",
        NaiveDate::from_ymd_opt(2025, 6, 4).unwrap(),
        "60",
    )
    .await;
    snap(&pool, fx.holding, 1, "60").await;
    snap(&pool, fx.holding, 10, "83").await;
    txn(&pool, fx.account, "t1", "buy", "-146.17", 3).await;

    let got = suggest_lots(&pool, fx.user, fx.holding).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].date, oct(3));
    assert_eq!(got[0].quantity, dec("23"));
}

fn cand(id: u128, d: u32, amount: &str) -> Candidate {
    Candidate {
        txn_id: Uuid::from_u128(id),
        day: oct(d),
        amount: dec(amount),
    }
}
fn jump(holding: u128, dq: &str, candidates: Vec<Candidate>) -> Jump {
    Jump {
        holding_id: Uuid::from_u128(holding),
        day: oct(8),
        dq: dec(dq),
        open: true,
        candidates,
    }
}
fn closed(mut j: Jump) -> Jump {
    j.open = false;
    j
}

#[test]
fn one_jump_one_candidate_is_suggested() {
    let got = pick(&[jump(1, "23", vec![cand(10, 8, "-146.17")])]);
    assert_eq!(
        got,
        vec![Suggestion {
            holding_id: Uuid::from_u128(1),
            side: LotSide::Buy,
            date: oct(8),
            quantity: dec("23"),
            unit_price: dec("6.35521739"),
            fee: Decimal::ZERO,
        }]
    );
}

#[test]
fn the_sign_of_the_amount_is_ignored() {
    let got = pick(&[jump(1, "2", vec![cand(10, 8, "100")])]);
    assert_eq!(got[0].side, LotSide::Buy);
    assert_eq!(got[0].unit_price, dec("50"));
}

#[test]
fn a_sale_has_a_positive_quantity_and_price() {
    let got = pick(&[jump(1, "-10", vec![cand(10, 8, "63.60")])]);
    assert_eq!(got[0].side, LotSide::Sell);
    assert_eq!(got[0].quantity, dec("10"));
    assert_eq!(got[0].unit_price, dec("6.36"));
}

#[test]
fn two_candidates_suggest_nothing() {
    let got = pick(&[jump(
        1,
        "23",
        vec![cand(10, 8, "-146.17"), cand(11, 9, "-146.00")],
    )]);
    assert!(got.is_empty());
}

#[test]
fn no_candidate_suggests_nothing() {
    assert!(pick(&[jump(1, "23", vec![])]).is_empty());
}

#[test]
fn a_transaction_claimed_by_two_jumps_suggests_neither() {
    let got = pick(&[
        jump(1, "10", vec![cand(10, 8, "-100")]),
        jump(2, "5", vec![cand(10, 8, "-100")]),
    ]);
    assert!(got.is_empty());
}

#[test]
fn two_jumps_with_their_own_transaction_are_both_suggested() {
    let got = pick(&[
        jump(1, "10", vec![cand(10, 8, "-100")]),
        jump(2, "5", vec![cand(11, 8, "-50")]),
    ]);
    assert_eq!(got.len(), 2);
}

#[test]
fn a_closed_jump_still_claims_its_transaction() {
    let got = pick(&[
        closed(jump(1, "10", vec![cand(10, 8, "-100")])),
        jump(2, "5", vec![cand(10, 8, "-100")]),
    ]);
    assert!(got.is_empty());
}

#[test]
fn a_closed_jump_alone_suggests_nothing() {
    let got = pick(&[closed(jump(1, "10", vec![cand(10, 8, "-100")]))]);
    assert!(got.is_empty());
}

#[test]
fn the_quantity_is_written_without_trailing_zeros() {
    let got = pick(&[jump(1, "23.000000", vec![cand(10, 8, "-146.1700000000")])]);
    assert_eq!(got[0].quantity.to_string(), "23");
    assert_eq!(got[0].unit_price.to_string(), "6.35521739");
}
