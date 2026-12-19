//! Prices and fund breakdowns try their providers in order: docs/DESIGN.md, Providers.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use gripsou_core::composition_sync::fetch_composition_for_connection;
use gripsou_core::dto::{Composition, CountryWeight, InstrumentRef, PricePoint};
use gripsou_core::price_sync::fetch_prices_for_connection;
use gripsou_core::provider::{CompositionProvider, PriceProvider, ProviderError};
use gripsou_core::testkit;
use rust_decimal::Decimal;
use sqlx::PgPool;

/// What a provider answers for the one equity `seed_one_equity` holds.
#[derive(Clone, Copy)]
enum Answer {
    Found,
    Nothing,
    Down,
}

/// Records which provider was asked, in order.
type Calls = Arc<Mutex<Vec<&'static str>>>;

struct Fake {
    key: &'static str,
    answer: Answer,
    calls: Calls,
}

impl Fake {
    fn ask(&self) -> Result<Option<String>, ProviderError> {
        self.calls.lock().unwrap().push(self.key);
        match self.answer {
            Answer::Found => Ok(Some(format!("{}-sym", self.key))),
            Answer::Nothing => Ok(None),
            Answer::Down => Err(ProviderError::Other("503".into())),
        }
    }
}

#[async_trait]
impl PriceProvider for Fake {
    fn key(&self) -> &str {
        self.key
    }
    fn supports(&self, instrument: &InstrumentRef) -> bool {
        instrument.kind != "cash"
    }
    async fn resolve_symbol(&self, _: &InstrumentRef) -> Result<Option<String>, ProviderError> {
        self.ask()
    }
    async fn fetch_prices(
        &self,
        _: &str,
        _: Option<chrono::DateTime<Utc>>,
    ) -> Result<Vec<PricePoint>, ProviderError> {
        Ok(vec![PricePoint {
            ts: Utc::now(),
            unit_price: Decimal::ONE,
            currency: "USD".into(),
        }])
    }
}

#[async_trait]
impl CompositionProvider for Fake {
    fn key(&self) -> &str {
        self.key
    }
    async fn resolve_symbol(&self, _: &InstrumentRef) -> Result<Option<String>, ProviderError> {
        self.ask()
    }
    async fn fetch_composition(&self, _: &str) -> Result<Composition, ProviderError> {
        Ok(Composition {
            countries: vec![CountryWeight {
                country: self.key.into(),
                weight: 1.0,
            }],
            sectors: Vec::new(),
        })
    }
}

fn fakes<T: ?Sized>(
    answers: &[(&'static str, Answer)],
    calls: &Calls,
    boxed: fn(Fake) -> Box<T>,
) -> Vec<Box<T>> {
    answers
        .iter()
        .map(|&(key, answer)| {
            boxed(Fake {
                key,
                answer,
                calls: calls.clone(),
            })
        })
        .collect()
}

fn prices(answers: &[(&'static str, Answer)], calls: &Calls) -> Vec<Box<dyn PriceProvider>> {
    fakes(answers, calls, |f| Box::new(f))
}

fn compositions(
    answers: &[(&'static str, Answer)],
    calls: &Calls,
) -> Vec<Box<dyn CompositionProvider>> {
    fakes(answers, calls, |f| Box::new(f))
}

async fn equity_meta(pool: &PgPool) -> serde_json::Value {
    sqlx::query_scalar("select meta from instrument where kind <> 'cash'")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn clear_prices(pool: &PgPool) {
    sqlx::query("delete from price")
        .execute(pool)
        .await
        .unwrap();
}

#[gripsou_core::testkit::db_test]
async fn a_price_provider_with_nothing_hands_over_to_the_next(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let calls = Calls::default();
    let chain = prices(&[("a", Answer::Nothing), ("b", Answer::Found)], &calls);
    let s = fetch_prices_for_connection(&pool, conn, &chain)
        .await
        .unwrap();
    assert_eq!((s.unresolved, s.resolved, s.prices_inserted), (1, 1, 1));
    let meta = equity_meta(&pool).await;
    assert_eq!(meta["a_resolution"], "unresolved");
    assert_eq!(meta["b_symbol"], "b-sym");

    clear_prices(&pool).await;
    fetch_prices_for_connection(&pool, conn, &chain)
        .await
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), ["a", "b"], "a is not asked again");
}

#[gripsou_core::testkit::db_test]
async fn a_price_provider_that_fails_keeps_the_instrument(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let calls = Calls::default();
    let chain = prices(&[("a", Answer::Down), ("b", Answer::Found)], &calls);
    let s = fetch_prices_for_connection(&pool, conn, &chain)
        .await
        .unwrap();
    assert_eq!((s.failed, s.prices_inserted), (1, 0));
    assert_eq!(*calls.lock().unwrap(), ["a"], "b never takes it over");
    assert!(equity_meta(&pool).await.get("a_resolution").is_none());
}

#[gripsou_core::testkit::db_test]
async fn an_instrument_keeps_the_price_provider_that_has_its_symbol(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let calls = Calls::default();
    fetch_prices_for_connection(&pool, conn, &prices(&[("b", Answer::Found)], &calls))
        .await
        .unwrap();
    clear_prices(&pool).await;

    // A provider ahead of `b`, switched on later, doesn't take the series over.
    let s = fetch_prices_for_connection(
        &pool,
        conn,
        &prices(&[("a", Answer::Found), ("b", Answer::Found)], &calls),
    )
    .await
    .unwrap();
    assert_eq!((s.resolved, s.prices_inserted), (0, 1));
    assert_eq!(*calls.lock().unwrap(), ["b"], "a is never asked");
    assert!(equity_meta(&pool).await.get("a_symbol").is_none());
}

#[gripsou_core::testkit::db_test]
async fn a_breakdown_provider_with_nothing_hands_over_to_the_next(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let calls = Calls::default();
    let chain = compositions(&[("a", Answer::Nothing), ("b", Answer::Found)], &calls);
    let s = fetch_composition_for_connection(&pool, conn, &chain)
        .await
        .unwrap();
    assert_eq!((s.unresolved, s.fetched), (1, 1));
    let meta = equity_meta(&pool).await;
    assert_eq!(meta["a_resolution"], "unresolved");
    assert_eq!(meta["composition"]["countries"][0]["country"], "b");
}

#[gripsou_core::testkit::db_test]
async fn a_breakdown_provider_that_fails_keeps_the_fund(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let calls = Calls::default();
    let chain = compositions(&[("a", Answer::Down), ("b", Answer::Found)], &calls);
    let s = fetch_composition_for_connection(&pool, conn, &chain)
        .await
        .unwrap();
    assert_eq!((s.failed, s.fetched), (1, 0));
    assert_eq!(*calls.lock().unwrap(), ["a"]);
}

/// A breakdown is replaced whole, so the provider placed first takes a fund over at its next refresh.
#[gripsou_core::testkit::db_test]
async fn a_breakdown_provider_placed_first_takes_the_fund_over(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let calls = Calls::default();
    fetch_composition_for_connection(&pool, conn, &compositions(&[("b", Answer::Found)], &calls))
        .await
        .unwrap();
    sqlx::query("update instrument set meta = meta - 'composition'")
        .execute(&pool)
        .await
        .unwrap();

    fetch_composition_for_connection(
        &pool,
        conn,
        &compositions(&[("a", Answer::Found), ("b", Answer::Found)], &calls),
    )
    .await
    .unwrap();
    assert_eq!(*calls.lock().unwrap(), ["b", "a"]);
    assert_eq!(
        equity_meta(&pool).await["composition"]["countries"][0]["country"],
        "a"
    );
}

/// A provider added later still tries the funds every earlier one gave up on.
#[gripsou_core::testkit::db_test]
async fn a_fund_every_provider_gave_up_on_waits_for_a_new_one(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let calls = Calls::default();
    let first = compositions(&[("a", Answer::Nothing)], &calls);
    fetch_composition_for_connection(&pool, conn, &first)
        .await
        .unwrap();
    let again = fetch_composition_for_connection(&pool, conn, &first)
        .await
        .unwrap();
    assert_eq!(again, Default::default(), "not eligible any more");

    let s = fetch_composition_for_connection(
        &pool,
        conn,
        &compositions(&[("a", Answer::Nothing), ("b", Answer::Found)], &calls),
    )
    .await
    .unwrap();
    assert_eq!(s.fetched, 1);
    assert_eq!(*calls.lock().unwrap(), ["a", "b"]);
}

#[gripsou_core::testkit::db_test]
async fn no_breakdown_provider_fetches_nothing(pool: PgPool) {
    let conn = testkit::seed_one_equity(&pool).await;
    let s = fetch_composition_for_connection(&pool, conn, &[])
        .await
        .unwrap();
    assert_eq!(s, Default::default());
}
