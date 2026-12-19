use gripsou_core::budget::vocab::AiRunOutcome;
use gripsou_core::testkit::seed_user_and_connection;
use std::collections::BTreeMap;

use gripsou_core::budget::ai_cost::{cost_of, usage_report};
use gripsou_core::categorize::Usage;
use gripsou_core::repo::budget::ai::{finish_run, record_usage, start_run, usage_by_model};
use gripsou_core::repo::settings::{ModelPrice, budget_ai_prices, set_budget_ai_prices};
use rust_decimal::Decimal;
use sqlx::PgPool;
use std::str::FromStr;
use uuid::Uuid;

struct Run {
    model: &'static str,
    tokens_in: Option<i64>,
    tokens_out: Option<i64>,
}

fn run(model: &'static str, tokens_in: Option<i64>, tokens_out: Option<i64>) -> Run {
    Run {
        model,
        tokens_in,
        tokens_out,
    }
}

async fn insert_run(pool: &PgPool, user_id: Uuid, r: &Run) -> anyhow::Result<()> {
    let id = start_run(pool, user_id, r.model).await?;
    let usage = Usage {
        tokens_in: r.tokens_in.unwrap_or(0),
        tokens_out: r.tokens_out.unwrap_or(0),
        complete: r.tokens_in.is_some() && r.tokens_out.is_some(),
    };
    record_usage(pool, id, usage).await?;
    finish_run(pool, id, AiRunOutcome::Ok, None).await?;
    Ok(())
}

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

#[gripsou_core::testkit::db_test]
async fn prices_round_trip_and_default_to_empty(pool: PgPool) -> anyhow::Result<()> {
    assert!(budget_ai_prices(&pool).await?.is_empty());

    let prices = BTreeMap::from([(
        "jev:jev-latest".to_string(),
        ModelPrice {
            input: d("0.042"),
            output: d("0"),
        },
    )]);
    set_budget_ai_prices(&pool, &prices).await?;
    assert_eq!(budget_ai_prices(&pool).await?, prices);

    let raw: serde_json::Value =
        sqlx::query_scalar("select budget_ai_prices from app_settings where id = 1")
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        raw,
        serde_json::json!({"jev:jev-latest": {"in": "0.042", "out": "0"}})
    );

    set_budget_ai_prices(&pool, &BTreeMap::new()).await?;
    assert!(budget_ai_prices(&pool).await?.is_empty());
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn usage_sums_every_user_per_model(pool: PgPool) -> anyhow::Result<()> {
    let (alice, _) = seed_user_and_connection(&pool).await;
    let (bob, _) = seed_user_and_connection(&pool).await;
    insert_run(
        &pool,
        alice,
        &run("jev:jev-latest", Some(2_000_000_000), Some(10)),
    )
    .await?;
    insert_run(
        &pool,
        bob,
        &run("jev:jev-latest", Some(2_000_000_000), Some(20)),
    )
    .await?;
    insert_run(&pool, bob, &run("jev:jev-latest", None, Some(5))).await?;
    insert_run(&pool, alice, &run("alpha:flash", Some(1), None)).await?;

    let rows = usage_by_model(&pool).await?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].model, "alpha:flash");
    assert_eq!(rows[0].runs, 1);
    assert_eq!(rows[0].runs_without_usage, 1);
    assert_eq!(rows[0].tokens_in, 1);
    assert_eq!(rows[0].tokens_out, 0);
    assert_eq!(rows[1].model, "jev:jev-latest");
    assert_eq!(rows[1].runs, 3);
    assert_eq!(rows[1].runs_without_usage, 1);
    assert_eq!(rows[1].tokens_in, 4_000_000_000, "sums past i32::MAX");
    assert_eq!(rows[1].tokens_out, 35);
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn report_prices_known_models_only(pool: PgPool) -> anyhow::Result<()> {
    let (user, _) = seed_user_and_connection(&pool).await;
    insert_run(
        &pool,
        user,
        &run("jev:jev-latest", Some(9_000_000), Some(4_000_000)),
    )
    .await?;
    insert_run(
        &pool,
        user,
        &run("jev:jev-latest", Some(495_459), Some(484_808)),
    )
    .await?;
    insert_run(&pool, user, &run("jev:jev-latest", None, None)).await?;
    insert_run(
        &pool,
        user,
        &run("alpha:flash", Some(1_000_000), Some(1_000_000)),
    )
    .await?;
    set_budget_ai_prices(
        &pool,
        &BTreeMap::from([
            (
                "jev:jev-latest".to_string(),
                ModelPrice {
                    input: d("0.042"),
                    output: d("0.1"),
                },
            ),
            (
                "unused:model".to_string(),
                ModelPrice {
                    input: d("1"),
                    output: d("1"),
                },
            ),
        ]),
    )
    .await?;

    let report = usage_report(&pool).await?;

    assert_eq!(
        report.models.len(),
        2,
        "priced-but-unused models are omitted"
    );
    let other = &report.models[0];
    assert_eq!(other.model, "alpha:flash");
    assert_eq!(other.price, None);
    assert_eq!(other.cost, None);
    let jev = &report.models[1];
    assert_eq!(jev.runs, 3);
    assert_eq!(jev.runs_without_usage, 1);
    assert_eq!(jev.tokens_in, 9_495_459);
    assert_eq!(jev.tokens_out, 4_484_808);
    assert_eq!(jev.cost, Some(d("0.847290078")));
    assert_eq!(report.total_cost, d("0.847290078"));
    Ok(())
}

#[gripsou_core::testkit::db_test]
async fn a_run_with_one_unreported_call_counts_as_without_usage(
    pool: PgPool,
) -> anyhow::Result<()> {
    let (user, _) = seed_user_and_connection(&pool).await;
    let id = start_run(&pool, user, "jev:jev-latest").await?;
    record_usage(&pool, id, Usage::known(300, 30)).await?;
    record_usage(&pool, id, Usage::default()).await?;
    record_usage(&pool, id, Usage::known(200, 20)).await?;
    finish_run(&pool, id, AiRunOutcome::Ok, None).await?;

    let rows = usage_by_model(&pool).await?;
    assert_eq!(rows[0].runs_without_usage, 1, "a floor, not the bill");
    assert_eq!(rows[0].tokens_in, 500, "the known calls still count");
    assert_eq!(rows[0].tokens_out, 50);
    Ok(())
}

#[test]
fn cost_is_per_million_tokens() {
    let p = ModelPrice {
        input: Decimal::new(10, 2),
        output: Decimal::new(40, 2),
    };
    assert_eq!(cost_of(1_000_000, 500_000, &p), Decimal::new(30, 2));
    assert_eq!(cost_of(0, 0, &p), Decimal::ZERO);
    assert_eq!(cost_of(1, 0, &p), Decimal::new(1, 7));
}
