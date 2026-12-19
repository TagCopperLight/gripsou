use gripsou_core::dto::InstrumentRef;
use gripsou_core::provider::PriceProvider;
use gripsou_providers::yahoo::YahooPriceProvider;

fn yahoo() -> YahooPriceProvider {
    YahooPriceProvider::new("EUR".into()).unwrap()
}

fn iref(kind: &str, isin: Option<&str>, symbol: Option<&str>) -> InstrumentRef {
    InstrumentRef {
        kind: kind.into(),
        symbol: symbol.map(Into::into),
        isin: isin.map(Into::into),
        name: "X".into(),
        currency: "EUR".into(),
    }
}

fn cash(currency: &str) -> InstrumentRef {
    InstrumentRef {
        kind: "cash".into(),
        symbol: None,
        isin: None,
        name: currency.into(),
        currency: currency.into(),
    }
}

#[test]
fn supports_equity_with_isin() {
    assert!(yahoo().supports(&iref("equity", Some("FR0000121014"), None)));
}

#[test]
fn supports_etf_with_symbol_only() {
    assert!(yahoo().supports(&iref("etf", None, Some("CSPX.L"))));
}

#[test]
fn rejects_an_instrument_without_an_identifier() {
    assert!(!yahoo().supports(&iref("equity", None, None)));
}

#[test]
fn supports_foreign_cash_but_not_the_pivot() {
    let y = yahoo();
    assert!(y.supports(&cash("CNY")));
    assert!(!y.supports(&cash("EUR")), "no EUREUR=X exists");
    assert!(
        !y.supports(&cash("")),
        "an unlabelled currency is unfetchable"
    );
}

#[tokio::test]
async fn builds_the_fx_pair_symbol() {
    let y = yahoo();
    assert_eq!(
        y.resolve_symbol(&cash("CNY")).await.unwrap().as_deref(),
        Some("CNYEUR=X")
    );
    assert_eq!(
        y.resolve_symbol(&cash("USD")).await.unwrap().as_deref(),
        Some("USDEUR=X")
    );
}
