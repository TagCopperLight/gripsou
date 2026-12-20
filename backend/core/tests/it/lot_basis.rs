use chrono::NaiveDate;
use gripsou_core::repo::account::upsert_account;
use gripsou_core::repo::holding::upsert_holding;
use gripsou_core::repo::instrument::resolve_instrument;
use gripsou_core::repo::lot::LotSide;
use gripsou_core::testkit::{self, Lot, checking_account, seed_connection};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

fn dec(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn day(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

async fn add_lot(
    pool: &PgPool,
    holding_id: Uuid,
    side: &'static str,
    on: &str,
    quantity: &str,
    unit_price: &str,
    fee: &str,
) {
    let lot = Lot {
        side: LotSide::parse(side).unwrap(),
        ..Lot::buy(day(on), dec(quantity), dec(unit_price)).fee(dec(fee))
    };
    testkit::seed_lot(pool, holding_id, lot).await;
}

async fn basis_on(
    pool: &PgPool,
    holding_id: Uuid,
    on: &str,
) -> (Decimal, Option<Decimal>, Decimal) {
    sqlx::query_as(
        "select basis, mean_price, realised from lot_basis(array[$1]::uuid[], array[$2]::date[])",
    )
    .bind(holding_id)
    .bind(day(on))
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn seed(pool: &PgPool, quantity: &str, cost_basis: &str) -> Uuid {
    let conn_id = seed_connection(pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let account_id = upsert_account(&mut conn, conn_id, &checking_account("acct-1"))
        .await
        .unwrap();
    let holding_id = testkit::seed_equity_holding(pool, account_id, "PUST", dec(quantity)).await;
    sqlx::query("update holding set cost_basis = $2 where id = $1")
        .bind(holding_id)
        .bind(dec(cost_basis))
        .execute(pool)
        .await
        .unwrap();
    holding_id
}

#[gripsou_core::testkit::db_test]
async fn fee_is_part_of_the_basis(pool: PgPool) {
    let h = seed(&pool, "2", "197.78").await;
    add_lot(&pool, h, "buy", "2026-06-01", "2", "98.37", "1.05").await;

    let (basis, mean_price, _) = basis_on(&pool, h, "2026-09-14").await;
    assert_eq!(basis, dec("197.79"));
    assert_eq!(mean_price, Some(dec("98.895")));
}

#[gripsou_core::testkit::db_test]
async fn a_sale_removes_cost_not_proceeds(pool: PgPool) {
    let h = seed(&pool, "5", "500").await;
    add_lot(&pool, h, "buy", "2026-01-01", "10", "100", "0").await;
    add_lot(&pool, h, "sell", "2026-02-01", "5", "200", "0").await;

    let (basis, _, realised) = basis_on(&pool, h, "2026-09-14").await;
    assert_eq!(
        basis,
        dec("500"),
        "10 bought at 100, 5 sold: 5 x 100 remains"
    );
    assert_eq!(realised, dec("500"), "5 x (200 - 100)");
}

#[gripsou_core::testkit::db_test]
async fn basis_walks_backward_through_the_lots(pool: PgPool) {
    let h = seed(&pool, "5", "500").await;
    add_lot(&pool, h, "buy", "2026-01-01", "10", "100", "0").await;
    add_lot(&pool, h, "sell", "2026-02-01", "5", "200", "0").await;

    let (before_buy, _, _) = basis_on(&pool, h, "2025-12-31").await;
    let (after_buy, _, r_after_buy) = basis_on(&pool, h, "2026-01-15").await;
    assert_eq!(before_buy, dec("0"));
    assert_eq!(after_buy, dec("1000"));
    assert_eq!(r_after_buy, dec("0"), "nothing is realised before the sale");
}

#[gripsou_core::testkit::db_test]
async fn partial_lots_anchor_on_the_provider_figure(pool: PgPool) {
    let h = seed(&pool, "10", "1200").await;
    add_lot(&pool, h, "buy", "2026-01-01", "4", "100", "0").await;

    let (today, _, _) = basis_on(&pool, h, "2026-09-14").await;
    let (before, _, _) = basis_on(&pool, h, "2025-12-31").await;
    assert_eq!(today, dec("1200"), "today anchors on holding.cost_basis");
    assert_eq!(
        before,
        dec("800"),
        "the 400 explained by the lot is walked off; 800 unexplained stays flat"
    );
}

#[gripsou_core::testkit::db_test]
async fn no_lots_falls_back_to_the_provider_figure(pool: PgPool) {
    let h = seed(&pool, "10", "1200").await;

    let (today, mean_price, _) = basis_on(&pool, h, "2026-09-14").await;
    let (before, _, _) = basis_on(&pool, h, "2020-01-01").await;
    assert_eq!(today, dec("1200"));
    assert_eq!(before, dec("1200"));
    assert_eq!(
        mean_price, None,
        "no buy lots recorded is not the same as a mean of zero"
    );
}

#[gripsou_core::testkit::db_test]
async fn mean_price_is_order_independent(pool: PgPool) {
    let a = seed(&pool, "15", "0").await;
    add_lot(&pool, a, "buy", "2026-01-01", "10", "20", "0").await;
    add_lot(&pool, a, "buy", "2026-03-01", "10", "30", "0").await;
    add_lot(&pool, a, "sell", "2026-02-01", "5", "35", "0").await;

    let (_, mean_price, _) = basis_on(&pool, a, "2026-09-14").await;
    assert_eq!(
        mean_price,
        Some(dec("25")),
        "(10x20 + 10x30) / 20, regardless of the sell's date"
    );
}

#[gripsou_core::testkit::db_test]
async fn cash_basis_is_the_balance_on_that_day(pool: PgPool) {
    let conn_id = seed_connection(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let account_id = upsert_account(&mut conn, conn_id, &checking_account("acct-1"))
        .await
        .unwrap();
    let holding = testkit::cash_holding("acct-1", dec("500"));
    let instrument_id = resolve_instrument(&mut conn, &holding.instrument)
        .await
        .unwrap();
    let h = upsert_holding(&mut conn, account_id, instrument_id, &holding)
        .await
        .unwrap();
    testkit::stamp_on(&pool, h, day("2026-01-15"), dec("300"), dec("300")).await;
    testkit::stamp_on(&pool, h, day("2026-06-15"), dec("500"), dec("500")).await;

    let (january, _, _) = basis_on(&pool, h, "2026-01-20").await;
    let (september, _, _) = basis_on(&pool, h, "2026-09-14").await;
    assert_eq!(january, dec("300"), "January's balance, not September's");
    assert_eq!(september, dec("500"));

    let (before_any_point, _, _) = basis_on(&pool, h, "2025-01-01").await;
    assert_eq!(
        before_any_point,
        dec("500"),
        "with no point at or before the day there is nothing better than the \
         provider's current figure; the chart drops that holding-day anyway"
    );
}

#[gripsou_core::testkit::db_test]
async fn rust_lot_schedule_matches_sql_lot_basis(pool: PgPool) {
    let h = seed(&pool, "12", "1500").await;
    add_lot(&pool, h, "buy", "2026-01-10", "5", "100.25", "1.50").await;
    add_lot(&pool, h, "buy", "2026-02-15", "6", "120.50", "2.00").await;
    add_lot(&pool, h, "sell", "2026-03-01", "3", "140.00", "1.00").await;

    let probe_days = vec![
        day("2025-12-31"),
        day("2026-01-10"),
        day("2026-02-01"),
        day("2026-02-15"),
        day("2026-03-01"),
        day("2026-06-01"),
    ];

    let sql_rows: Vec<(NaiveDate, Option<Decimal>, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "select as_of, mean_price, explained_qty, basis, realised \
         from lot_basis(array[$1]::uuid[], $2::date[]) \
         order by as_of",
    )
    .bind(h)
    .bind(&probe_days)
    .fetch_all(&pool)
    .await
    .unwrap();

    let lots = vec![
        (
            day("2026-01-10"),
            true,
            dec("5"),
            dec("100.25"),
            dec("1.50"),
        ),
        (
            day("2026-02-15"),
            true,
            dec("6"),
            dec("120.50"),
            dec("2.00"),
        ),
        (
            day("2026-03-01"),
            false,
            dec("3"),
            dec("140.00"),
            dec("1.00"),
        ),
    ];
    let sched = gripsou_core::valuation::LotSchedule::build(dec("12"), dec("1500"), &lots);
    let mut out_eq = vec![Decimal::ZERO; probe_days.len()];
    let mut out_basis = vec![Decimal::ZERO; probe_days.len()];
    sched.eval_sorted_days_full(&probe_days, &mut out_eq, &mut out_basis);

    assert_eq!(sql_rows.len(), probe_days.len());
    for (i, (as_of, mp, eq, bas, rl)) in sql_rows.into_iter().enumerate() {
        assert_eq!(as_of, probe_days[i]);
        let (at_eq, at_bas, at_rl) = sched.at(as_of);
        assert_eq!(out_eq[i], eq);
        assert_eq!(at_eq, eq);
        assert!((out_basis[i] - bas).abs() < dec("0.0000000001"));
        assert!((at_bas - bas).abs() < dec("0.0000000001"));
        assert!((at_rl - rl).abs() < dec("0.0000000001"));
        assert!((sched.mean_price.unwrap() - mp.unwrap()).abs() < dec("0.0000000001"));
    }
}

#[gripsou_core::testkit::db_test]
async fn pg_decimal_and_array_decoders_roundtrip(pool: PgPool) {
    use chrono::{DateTime, TimeZone, Utc};
    use gripsou_core::pg_decimal::{
        PgCurrencyVec, PgDateVec, PgDecimal, PgDecimalVec, PgTimestampVec,
    };

    let nums = vec![
        dec("0"),
        dec("0.0000"),
        dec("-12345.678901"),
        dec("99999999999999999999.12345678"),
        dec("0.000000000000000001"),
        dec("100000000"),
    ];
    for &n in &nums {
        let got: PgDecimal = sqlx::query_scalar("select $1::numeric")
            .bind(n)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(got.0, n);
    }

    let got_nums: PgDecimalVec = sqlx::query_scalar("select $1::numeric[]")
        .bind(&nums)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(got_nums.0, nums);

    let empty_nums: PgDecimalVec = sqlx::query_scalar("select '{}'::numeric[]")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(empty_nums.0.is_empty());

    let dates = vec![day("1999-12-31"), day("2000-01-01"), day("2026-12-20")];
    let got_dates: PgDateVec = sqlx::query_scalar("select $1::date[]")
        .bind(&dates)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(got_dates.0, dates);

    let timestamps: Vec<DateTime<Utc>> = vec![
        Utc.with_ymd_and_hms(1999, 12, 31, 23, 59, 59).unwrap(),
        Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 6, 15, 14, 30, 45).unwrap(),
    ];
    let got_ts: PgTimestampVec = sqlx::query_scalar("select $1::timestamptz[]")
        .bind(&timestamps)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(got_ts.0, timestamps);

    let curs = vec![
        "EUR".to_string(),
        "EUR".to_string(),
        "USD".to_string(),
        "GBP".to_string(),
        "USD".to_string(),
    ];
    let got_curs: PgCurrencyVec = sqlx::query_scalar("select $1::text[]")
        .bind(&curs)
        .fetch_one(&pool)
        .await
        .unwrap();
    let expanded: Vec<String> = got_curs
        .ids
        .iter()
        .map(|&i| got_curs.dict[i as usize].clone())
        .collect();
    assert_eq!(expanded, curs);
    assert_eq!(got_curs.dict.len(), 3);
}
