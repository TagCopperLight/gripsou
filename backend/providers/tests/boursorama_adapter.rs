use gripsou_core::dto::{InstrumentRef, Sector};
use gripsou_core::provider::CompositionProvider;
use gripsou_providers::boursorama::BoursoramaCompositionProvider;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const COMPOSITION_FIXTURE: &str = include_str!("fixtures/boursorama/composition_pust.html");

fn iref(symbol: &str) -> InstrumentRef {
    InstrumentRef {
        kind: "equity".into(),
        symbol: Some(symbol.into()),
        isin: None,
        name: "Amundi PEA Nasdaq-100".into(),
        currency: "EUR".into(),
    }
}

#[tokio::test]
async fn resolve_symbol_reads_search_redirect_location() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/recherche/"))
        .and(query_param("query", "PUST"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/cours/1rTPUST/"))
        .mount(&server)
        .await;

    let p = BoursoramaCompositionProvider::new(server.uri());
    let got = p.resolve_symbol(&iref("PUST.PA")).await.unwrap();
    assert_eq!(got, Some("1rTPUST".to_string()));
}

#[tokio::test]
async fn resolve_symbol_none_when_search_does_not_redirect() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/recherche/"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>results list</html>"))
        .mount(&server)
        .await;

    let p = BoursoramaCompositionProvider::new(server.uri());
    let got = p.resolve_symbol(&iref("NOPE")).await.unwrap();
    assert_eq!(got, None);
}

#[tokio::test]
async fn fetch_composition_extracts_country_and_sector_from_real_page() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/bourse/trackers/cours/composition/1rTPUST/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPOSITION_FIXTURE))
        .mount(&server)
        .await;

    let p = BoursoramaCompositionProvider::new(server.uri());
    let comp = p.fetch_composition("1rTPUST").await.unwrap();

    let countries: Vec<&str> = comp.countries.iter().map(|c| c.country.as_str()).collect();
    assert_eq!(countries, ["US", "NL", "CA"]);
    assert!((comp.countries[0].weight - 0.9755).abs() < 1e-9);
    assert_eq!(comp.sectors[0].sector, Sector::InformationTechnology);
    assert!((comp.sectors[0].weight - 0.5853).abs() < 1e-9);
    // Every one of the page's ten sector labels is known, so none falls to "other".
    assert_eq!(comp.sectors.len(), 10);
}

#[tokio::test]
async fn resolve_symbol_errors_when_boursorama_is_down_or_blocks() {
    for status in [403, 429, 500, 503] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/recherche/"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        let p = BoursoramaCompositionProvider::new(server.uri());
        assert!(
            p.resolve_symbol(&iref("PUST.PA")).await.is_err(),
            "status {status} must not read as 'no such fund'"
        );
    }
}

#[tokio::test]
async fn resolve_symbol_none_on_404() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/recherche/"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let p = BoursoramaCompositionProvider::new(server.uri());
    assert_eq!(p.resolve_symbol(&iref("NOPE")).await.unwrap(), None);
}

#[tokio::test]
async fn fetch_composition_errors_on_a_broken_chart() {
    let server = MockServer::start().await;
    let broken = r#"<script>"brs":{"valueField":"value","id":"regional"},"amChartData":[{"name":"US","value":</script>"#;
    Mock::given(method("GET"))
        .and(path("/bourse/trackers/cours/composition/X/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(broken))
        .mount(&server)
        .await;
    let p = BoursoramaCompositionProvider::new(server.uri());
    assert!(p.fetch_composition("X").await.is_err());
}
