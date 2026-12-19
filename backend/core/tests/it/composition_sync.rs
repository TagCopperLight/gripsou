use async_trait::async_trait;
use gripsou_core::composition_sync::fetch_composition_for_connection;
use gripsou_core::dto::{Composition, CountryWeight, InstrumentRef, Sector, SectorWeight};
use gripsou_core::provider::{CompositionProvider, ProviderError};
use gripsou_core::testkit;
use sqlx::PgPool;

struct MockComp {
    symbol: Option<String>,
    comp: Composition,
}

fn nonempty_comp() -> Composition {
    Composition {
        countries: vec![CountryWeight {
            country: "US".into(),
            weight: 0.6,
        }],
        sectors: vec![SectorWeight {
            sector: Sector::InformationTechnology,
            weight: 0.4,
        }],
    }
}

#[async_trait]
impl CompositionProvider for MockComp {
    fn key(&self) -> &str {
        "mock"
    }
    async fn resolve_symbol(&self, _i: &InstrumentRef) -> Result<Option<String>, ProviderError> {
        Ok(self.symbol.clone())
    }
    async fn fetch_composition(&self, _s: &str) -> Result<Composition, ProviderError> {
        Ok(self.comp.clone())
    }
}

fn one(p: MockComp) -> Vec<Box<dyn CompositionProvider>> {
    vec![Box::new(p)]
}

#[gripsou_core::testkit::db_test]
async fn stores_composition_without_touching_the_natural_key(pool: PgPool) {
    let conn_id = testkit::seed_one_equity(&pool).await;

    let provider = one(MockComp {
        symbol: Some("1rTX".into()),
        comp: nonempty_comp(),
    });
    let summary = fetch_composition_for_connection(&pool, conn_id, &provider[..])
        .await
        .unwrap();
    assert_eq!(summary.resolved, 1);
    assert_eq!(summary.fetched, 1);

    let row = sqlx::query!(r#"select kind, meta from instrument where kind <> 'cash' limit 1"#)
        .fetch_one(&pool)
        .await
        .unwrap();
    // `kind` is half the natural key the next sync resolves this row by, so the scrape must not relabel it.
    assert_eq!(row.kind, "equity", "provider kind left intact");
    assert_eq!(row.meta["composition"]["countries"][0]["country"], "US");

    let again = fetch_composition_for_connection(&pool, conn_id, &provider[..])
        .await
        .unwrap();
    assert_eq!(
        again,
        gripsou_core::composition_sync::CompositionSyncSummary::default()
    );
}

#[gripsou_core::testkit::db_test]
async fn marks_unresolved_when_no_tracker(pool: PgPool) {
    let conn_id = testkit::seed_one_equity(&pool).await;

    let provider = one(MockComp {
        symbol: None,
        comp: nonempty_comp(),
    });
    let summary = fetch_composition_for_connection(&pool, conn_id, &provider[..])
        .await
        .unwrap();
    assert_eq!(summary.unresolved, 1);

    let again = fetch_composition_for_connection(&pool, conn_id, &provider[..])
        .await
        .unwrap();
    assert_eq!(
        again,
        gripsou_core::composition_sync::CompositionSyncSummary::default()
    );
}

#[gripsou_core::testkit::db_test]
async fn marks_unresolved_when_composition_empty(pool: PgPool) {
    // Symbol resolves but the page has no breakdown: must not be stamped `etf`.
    let conn_id = testkit::seed_one_equity(&pool).await;

    let provider = one(MockComp {
        symbol: Some("1rTX".into()),
        comp: Composition::default(),
    });
    let summary = fetch_composition_for_connection(&pool, conn_id, &provider[..])
        .await
        .unwrap();
    assert_eq!(summary.resolved, 1);
    assert_eq!(summary.fetched, 0);
    assert_eq!(summary.unresolved, 1);

    let row = sqlx::query!(r#"select kind, meta from instrument where kind <> 'cash' limit 1"#)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(row.kind, "equity");
    assert_eq!(row.meta["mock_resolution"], "unresolved");
    assert!(row.meta.get("composition").is_none());
}

struct FailingResolve;

#[async_trait]
impl CompositionProvider for FailingResolve {
    fn key(&self) -> &str {
        "mock"
    }
    async fn resolve_symbol(&self, _i: &InstrumentRef) -> Result<Option<String>, ProviderError> {
        Err(ProviderError::Other("503".into()))
    }
    async fn fetch_composition(&self, _s: &str) -> Result<Composition, ProviderError> {
        unreachable!("no symbol was resolved")
    }
}

// An unavailable source is not "no composition": the instrument stays eligible.
#[gripsou_core::testkit::db_test]
async fn an_unavailable_source_is_a_failure_not_an_unresolved_mark(pool: PgPool) {
    let conn_id = testkit::seed_one_equity(&pool).await;

    let summary = fetch_composition_for_connection(&pool, conn_id, &[Box::new(FailingResolve)])
        .await
        .unwrap();
    assert_eq!(summary.failed, 1);
    assert_eq!(summary.unresolved, 0);

    let status: Option<String> = sqlx::query_scalar(
        "select meta->>'mock_resolution' from instrument where kind <> 'cash' limit 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(status, None);
}
