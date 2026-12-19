use gripsou_core::dto::{InstrumentRef, Sector};
use gripsou_core::provider::CompositionProvider;
use gripsou_providers::bnp::BnpCompositionProvider;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FUNDSHEET_STOXX600: &str = include_str!("fixtures/bnp/fundsheet_stoxx600.json");
const FUNDSHEET_UNKNOWN: &str = include_str!("fixtures/bnp/fundsheet_unknown.json");
const HOLDINGS_STOXX600: &str = include_str!("fixtures/bnp/holdings_stoxx600.json");
const HOLDINGS_SP500: &str = include_str!("fixtures/bnp/holdings_sp500.json");

/// The server stops when dropped, so the caller keeps it.
async fn serving(route: &str, status: u16, body: &str) -> (MockServer, BnpCompositionProvider) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&server)
        .await;
    let p = BnpCompositionProvider::new(server.uri());
    (server, p)
}

fn fund(isin: Option<&str>) -> InstrumentRef {
    InstrumentRef {
        kind: "etf".into(),
        symbol: Some("ETZ.PA".into()),
        isin: isin.map(str::to_string),
        name: "BNP Paribas Easy Stoxx Europe 600".into(),
        currency: "EUR".into(),
    }
}

const SHEET_ROUTE: &str = "/push/fundsheet/IP_FR-IND/FRE/FRA/FR0011550672";

#[tokio::test]
async fn the_fund_sheet_gives_the_share_id() {
    let (_server, p) = serving(SHEET_ROUTE, 200, FUNDSHEET_STOXX600).await;
    assert_eq!(
        p.resolve_symbol(&fund(Some("FR0011550672")))
            .await
            .unwrap()
            .as_deref(),
        Some("14263")
    );
    assert_eq!(p.resolve_symbol(&fund(None)).await.unwrap(), None);
}

#[tokio::test]
async fn a_fund_bnp_does_not_know_has_no_symbol() {
    let (_server, p) = serving(SHEET_ROUTE, 404, FUNDSHEET_UNKNOWN).await;
    assert_eq!(
        p.resolve_symbol(&fund(Some("FR0011550672"))).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn bnp_failing_is_an_error_not_an_unknown_fund() {
    for (status, body) in [
        (404, "{\"key\":\"ROUTE_NOT_FOUND\"}"),
        (403, ""),
        (500, ""),
        (503, ""),
    ] {
        let (_server, p) = serving(SHEET_ROUTE, status, body).await;
        assert!(
            p.resolve_symbol(&fund(Some("FR0011550672"))).await.is_err(),
            "status {status} must be an error"
        );
        let (_server, p) = serving("/push/holdings/FRE/14263", status, body).await;
        assert!(
            p.fetch_composition("14263").await.is_err(),
            "status {status} must be an error"
        );
    }
}

#[tokio::test]
async fn a_swap_fund_gets_its_index_breakdown_not_its_basket() {
    let (_server, p) = serving("/push/holdings/FRE/14263", 200, HOLDINGS_STOXX600).await;
    let comp = p.fetch_composition("14263").await.unwrap();

    // The basket holds no British stock; the index is a fifth British.
    let gb = comp.countries.iter().find(|c| c.country == "GB").unwrap();
    assert!((gb.weight - 0.1915).abs() < 1e-4);
    let fin = comp
        .sectors
        .iter()
        .find(|s| s.sector == Sector::Financials)
        .unwrap();
    assert!((fin.weight - 0.2521).abs() < 1e-4);
    // "Autres", "Europe" and "Liquidités" are left unlisted, like the rest of a fund.
    assert_eq!(comp.countries.len(), 9);
    assert_eq!(comp.sectors.len(), 10);
    let listed: f64 = comp.sectors.iter().map(|s| s.weight).sum();
    assert!((listed - 0.9895).abs() < 1e-3, "{listed}");
}

#[tokio::test]
async fn a_fund_without_a_country_chart_is_passed_on() {
    let (_server, p) = serving("/push/holdings/FRE/14258", 200, HOLDINGS_SP500).await;
    assert!(p.fetch_composition("14258").await.unwrap().is_empty());

    let (_server, p) = serving("/push/holdings/FRE/99999999", 200, "{}").await;
    assert!(p.fetch_composition("99999999").await.unwrap().is_empty());
}
