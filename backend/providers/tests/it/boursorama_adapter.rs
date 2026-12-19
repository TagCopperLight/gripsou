use gripsou_core::dto::{InstrumentRef, Sector};
use gripsou_core::provider::CompositionProvider;
use gripsou_providers::boursorama::BoursoramaCompositionProvider;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const COMPOSITION_FIXTURE: &str = include_str!("../fixtures/boursorama/composition_pust.html");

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

const SAMPLE: &str = r#"
  {"amChartConfig":{"brs":{"categoryField":"name","valueField":"value","id":"regional"}},"amChartData":[{"name":"Etats-Unis","value":97.55},{"name":"Pays-Bas","value":0.84}]}
  {"amChartConfig":{"brs":{"categoryField":"name","valueField":"value","id":"portfolio"}},"amChartData":[{"name":"Actions","value":100}]}
  {"amChartConfig":{"brs":{"categoryField":"name","valueField":"value","id":"sector"}},"amChartData":[{"name":"Technologie","value":58.53},{"name":"Biens de consommation défensive","value":4.2}]}
"#;

async fn composition_of(html: &str) -> gripsou_core::dto::Composition {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/bourse/trackers/cours/composition/X/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(html))
        .mount(&server)
        .await;
    BoursoramaCompositionProvider::new(server.uri())
        .fetch_composition("X")
        .await
        .unwrap()
}

fn chart(id: &str, points: &[(&str, f64)]) -> String {
    let data: Vec<_> = points
        .iter()
        .map(|(name, value)| serde_json::json!({ "name": name, "value": value }))
        .collect();
    format!(
        r#"{{"amChartConfig":{{"brs":{{"categoryField":"name","valueField":"value","id":"{id}"}}}},"amChartData":{}}}"#,
        serde_json::Value::Array(data)
    )
}

async fn resolved_from(query: &str, location: &str) -> Option<String> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/recherche/"))
        .and(query_param("query", query))
        .respond_with(ResponseTemplate::new(302).insert_header("location", location))
        .mount(&server)
        .await;
    BoursoramaCompositionProvider::new(server.uri())
        .resolve_symbol(&iref(query))
        .await
        .unwrap()
}

#[tokio::test]
async fn resolve_symbol_searches_a_symbol_without_suffix_as_is() {
    assert_eq!(
        resolved_from("CW8", "/bourse/trackers/cours/1rTCW8")
            .await
            .as_deref(),
        Some("1rTCW8")
    );
}

#[tokio::test]
async fn resolve_symbol_takes_the_last_segment_of_the_redirect() {
    assert_eq!(
        resolved_from("PUST", "/cours/1rTPUST/").await.as_deref(),
        Some("1rTPUST")
    );
    assert_eq!(
        resolved_from("PUST", "/bourse/trackers/cours/1rTCW8")
            .await
            .as_deref(),
        Some("1rTCW8")
    );
    assert_eq!(resolved_from("PUST", "/").await, None);
    assert_eq!(resolved_from("PUST", "").await, None);
}

#[tokio::test]
async fn fetch_composition_reads_regional_with_ratio_weights() {
    let c = composition_of(SAMPLE).await;
    assert_eq!(c.countries.len(), 2);
    assert_eq!(c.countries[0].country, "US");
    assert!((c.countries[0].weight - 0.9755).abs() < 1e-9);
    assert!((c.countries[1].weight - 0.0084).abs() < 1e-9);
}

#[tokio::test]
async fn fetch_composition_reads_sector_and_decodes_unicode() {
    let c = composition_of(SAMPLE).await;
    assert_eq!(c.sectors.len(), 2);
    assert_eq!(c.sectors[0].sector, Sector::InformationTechnology);
    assert!((c.sectors[0].weight - 0.5853).abs() < 1e-9);
    assert_eq!(c.sectors[1].sector, Sector::ConsumerStaples);
}

#[tokio::test]
async fn a_sector_label_sent_twice_is_left_to_other_and_two_spellings_add_up() {
    let html = r#""valueField":"value","id":"sector"},"amChartData":[{"name":"Technologie","value":54.15},{"name":"Biens de consommation cycliques","value":12.12},{"name":"Biens de consommation cycliques","value":7.4},{"name":"Industriels","value":3.0},{"name":"Produits industriels","value":5.56}]"#;
    let c = composition_of(html).await;
    let sectors: Vec<Sector> = c.sectors.iter().map(|s| s.sector).collect();
    assert_eq!(
        sectors,
        [Sector::InformationTechnology, Sector::Industrials]
    );
    assert!((c.sectors[1].weight - 0.0856).abs() < 1e-9);
}

#[tokio::test]
async fn both_spellings_of_taiwan_are_taiwan() {
    for label in ["Taiwan", "Taïwan"] {
        let c = composition_of(&chart("regional", &[(label, 10.0)])).await;
        assert_eq!(c.countries.len(), 1, "{label}");
        assert_eq!(c.countries[0].country, "TW", "{label}");
    }
}

#[tokio::test]
async fn fetch_composition_is_empty_for_a_page_without_charts() {
    assert!(composition_of("<html>no charts</html>").await.is_empty());
    assert!(
        composition_of(&chart("portfolio", &[("Actions", 100.0)]))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_label_sent_twice_is_left_out_whole() {
    let c = composition_of(&chart(
        "regional",
        &[("Taiwan", 50.0), ("Taiwan", 20.0), ("Taïwan", 10.0)],
    ))
    .await;
    assert_eq!(c.countries.len(), 1);
    assert!((c.countries[0].weight - 0.1).abs() < 1e-9);
}

#[tokio::test]
async fn two_labels_of_one_country_are_one_line_and_unknown_or_rest_labels_are_left_out() {
    let html = [
        chart(
            "regional",
            &[
                ("Taiwan", 20.0),
                ("Taïwan", 10.0),
                ("Autres", 30.0),
                ("Atlantide", 40.0),
            ],
        ),
        chart("sector", &[("Technologie", 50.0), ("Mystère", 50.0)]),
    ]
    .join("\n");
    let c = composition_of(&html).await;
    assert_eq!(c.countries.len(), 1);
    assert_eq!(c.countries[0].country, "TW");
    assert!((c.countries[0].weight - 0.3).abs() < 1e-9);
    assert_eq!(c.sectors.len(), 1);
    assert_eq!(c.sectors[0].sector, Sector::InformationTechnology);
}
