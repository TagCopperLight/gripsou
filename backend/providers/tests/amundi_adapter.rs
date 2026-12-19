use gripsou_core::dto::{InstrumentRef, Sector};
use gripsou_core::provider::CompositionProvider;
use gripsou_providers::amundi::AmundiCompositionProvider;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PAASI: &str = include_str!("fixtures/amundi/products_paasi.json");
const UNKNOWN: &str = include_str!("fixtures/amundi/products_unknown.json");
const ENDPOINT: &str = "/mapi/ProductAPI/getProductsData";

/// The server stops when dropped, so the caller keeps it.
async fn serving(isin: &str, status: u16, body: &str) -> (MockServer, AmundiCompositionProvider) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(ENDPOINT))
        .and(body_partial_json(serde_json::json!({
            "productIds": [isin],
            "breakDown": { "aggregationFields": ["INDEX_COUNTRIES", "INDEX_SECTORS"] },
        })))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&server)
        .await;
    let p = AmundiCompositionProvider::new(server.uri());
    (server, p)
}

#[tokio::test]
async fn the_isin_is_the_symbol_and_a_fund_without_one_has_none() {
    let p = AmundiCompositionProvider::new("http://unused".into());
    let mut fund = InstrumentRef {
        kind: "etf".into(),
        symbol: Some("PAASI.PA".into()),
        isin: Some("FR0013412012".into()),
        name: "Amundi PEA Asie Emergente".into(),
        currency: "EUR".into(),
    };
    assert_eq!(
        p.resolve_symbol(&fund).await.unwrap().as_deref(),
        Some("FR0013412012")
    );
    fund.isin = None;
    assert_eq!(p.resolve_symbol(&fund).await.unwrap(), None);
}

#[tokio::test]
async fn a_swap_fund_gets_its_index_breakdown() {
    let (_server, p) = serving("FR0013412012", 200, PAASI).await;
    let comp = p.fetch_composition("FR0013412012").await.unwrap();

    let countries: Vec<&str> = comp.countries.iter().map(|c| c.country.as_str()).collect();
    assert_eq!(countries, ["TW", "CN", "KR", "IN", "TH", "MY", "ID", "PH"]);
    assert!((comp.countries[0].weight - 0.3326).abs() < 1e-4);
    assert_eq!(comp.sectors[0].sector, Sector::InformationTechnology);
    // Amundi's "Others" line is left unlisted, like the rest of a fund.
    assert_eq!(comp.sectors.len(), 9);
    let listed: f64 = comp.sectors.iter().map(|s| s.weight).sum();
    assert!((listed - 0.9849).abs() < 1e-3, "{listed}");
}

#[tokio::test]
async fn a_fund_amundi_does_not_know_has_no_breakdown() {
    let (_server, p) = serving("IE00B5L8K969", 200, UNKNOWN).await;
    assert!(
        p.fetch_composition("IE00B5L8K969")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn amundi_failing_is_an_error_not_an_empty_breakdown() {
    for status in [403, 429, 500, 503] {
        let (_server, p) = serving("FR0013412012", status, "").await;
        assert!(
            p.fetch_composition("FR0013412012").await.is_err(),
            "status {status} must be an error"
        );
    }
}
