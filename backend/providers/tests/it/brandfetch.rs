use gripsou_core::provider_config::ProviderConfig;
use gripsou_providers::registry::{Context, Providers};

fn providers() -> Providers {
    let mut c = ProviderConfig::default();
    c.set("brandfetch", "client_id", Some("cid".into()));
    let ctx = Context {
        public_url: "https://g.example".into(),
        pivot: "EUR".into(),
    };
    Providers::build(c, Default::default(), &ctx)
}

fn issuer_domain(name: &str) -> Option<String> {
    providers()
        .logos()
        .instrument("etf", name, None, None)
        .map(|url| {
            url.strip_prefix("https://cdn.brandfetch.io/")
                .and_then(|rest| rest.split_once('/'))
                .map(|(domain, _)| domain.to_string())
                .unwrap()
        })
}

#[test]
fn instrument_logo_prefers_issuer_then_isin_then_ticker() {
    let p = providers();
    let l = p.logos();
    assert_eq!(
        l.instrument(
            "etf",
            "AMUNDI PEA MONDE MSCI WORLD UCITS ETF ACC",
            Some("FR001400U5Q4"),
            None
        ),
        Some("https://cdn.brandfetch.io/amundi.com/fallback/404/theme/light?c=cid".into())
    );
    assert_eq!(
        l.instrument("equity", "Apple Inc.", Some("US0378331005"), Some("AAPL")),
        Some("https://cdn.brandfetch.io/isin/US0378331005/fallback/404/theme/light?c=cid".into())
    );
    assert_eq!(
        l.instrument("equity", "Apple Inc.", None, Some("AAPL")),
        Some("https://cdn.brandfetch.io/ticker/AAPL/fallback/404/theme/light?c=cid".into())
    );
    assert_eq!(l.instrument("equity", "Apple Inc.", None, None), None);
}

#[test]
fn issuer_is_a_whole_brand_at_the_start_of_the_name() {
    assert_eq!(
        issuer_domain("BNP PARIBAS EASY S&P 500 UCITS ETF EUR C").as_deref(),
        Some("bnpparibas-am.com")
    );
    assert_eq!(
        issuer_domain("iShares MSCI World Swap PEA").as_deref(),
        Some("ishares.com")
    );
    assert_eq!(
        issuer_domain("Lyxor MSCI World").as_deref(),
        Some("amundi.com")
    );
    assert_eq!(issuer_domain("BNP PARIBAS"), None);
    assert_eq!(issuer_domain("UBSOFT"), None);
    assert_eq!(issuer_domain("MSCI WORLD AMUNDI"), None);
}

#[test]
fn institution_logo_uses_its_providers_domain_and_the_client_id() {
    let p = providers();
    let l = p.logos();
    assert_eq!(
        l.institution("powens", Some("07d76adf-ae35-5b38-aca8-67aafba13169")),
        Some("https://cdn.brandfetch.io/boursorama.com/fallback/404/theme/light?c=cid".into())
    );
    assert_eq!(l.institution("powens", None), None);
    assert_eq!(l.institution("powens", Some("not-a-real-key")), None);
    assert_eq!(
        l.institution("other", Some("07d76adf-ae35-5b38-aca8-67aafba13169")),
        None
    );
    assert_eq!(l.instrument("cash", "Euro", None, Some("EUR")), None);
}
