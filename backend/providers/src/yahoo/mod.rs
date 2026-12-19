pub(crate) mod map;
pub(crate) mod search;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use gripsou_core::dto::{InstrumentRef, PricePoint};
use gripsou_core::provider::{PriceProvider, ProviderError};
use time::OffsetDateTime;
use yahoo_finance_api::YahooConnector;

use crate::registry::{About, Entry, Port};

use self::map::map_points;
use self::search::{Candidate, select_symbol};

pub const PROVIDER: Entry = Entry {
    about: About {
        key: "yahoo",
        display_name: "Yahoo Finance",
        description: "Daily prices of listed securities, and exchange rates.",
        fields: &[],
    },
    port: Port::Prices(|_, ctx| match YahooPriceProvider::new(ctx.pivot.clone()) {
        Ok(p) => Some(Box::new(p)),
        Err(e) => {
            tracing::error!(error = %gripsou_core::logs::error_chain(&e), "yahoo client failed");
            None
        }
    }),
};

pub struct YahooPriceProvider {
    connector: YahooConnector,
    pivot: String,
}

impl YahooPriceProvider {
    pub fn new(pivot: String) -> Result<Self, ProviderError> {
        let connector = YahooConnector::new()
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?;
        Ok(Self { connector, pivot })
    }
}

#[async_trait]
impl PriceProvider for YahooPriceProvider {
    fn key(&self) -> &str {
        PROVIDER.about.key
    }

    fn supports(&self, instrument: &InstrumentRef) -> bool {
        is_supported(instrument, &self.pivot)
    }

    async fn resolve_symbol(
        &self,
        instrument: &InstrumentRef,
    ) -> Result<Option<String>, ProviderError> {
        if instrument.kind == "cash" {
            return Ok(Some(fx_symbol(&instrument.currency, &self.pivot)));
        }

        let query = instrument
            .isin
            .as_deref()
            .or(instrument.symbol.as_deref())
            .ok_or_else(|| ProviderError::Other("instrument has no isin or symbol".into()))?;

        let res = self
            .connector
            .search_ticker(query)
            .await
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?;

        let candidates: Vec<Candidate> = res
            .quotes
            .iter()
            .map(|q| Candidate {
                symbol: q.symbol.clone(),
                quote_type: q.quote_type.clone(),
            })
            .collect();

        Ok(select_symbol(&candidates))
    }

    async fn fetch_prices(
        &self,
        symbol: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<PricePoint>, ProviderError> {
        let start_ts = since.map(|ts| ts.timestamp()).unwrap_or(0);
        let start = OffsetDateTime::from_unix_timestamp(start_ts)
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?;
        let end = OffsetDateTime::now_utc();

        let resp = self
            .connector
            .get_quote_history(symbol, start, end)
            .await
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?;

        // Report Yahoo's own currency. If missing, do not guess: an empty string matches no instrument
        // currency, so the orchestrator's currency guard drops the points rather than mislabel them.
        let currency = resp
            .metadata()
            .ok()
            .and_then(|m| m.currency)
            .unwrap_or_default();
        let rows: Vec<(i64, f64)> = resp
            .quotes()
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?
            .iter()
            .map(|q| (q.timestamp, q.close))
            .collect();

        Ok(map_points(&rows, &currency))
    }
}

pub(crate) fn fx_symbol(currency: &str, pivot: &str) -> String {
    format!("{currency}{pivot}=X")
}

/// A well-formed ISO 4217 code. Anything else (lowercase, free text, an injection attempt) must never
/// reach `fx_symbol` and so a live Yahoo URL.
fn is_iso_currency(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

pub(crate) fn is_supported(instrument: &InstrumentRef, pivot: &str) -> bool {
    if instrument.kind == "cash" {
        return is_iso_currency(&instrument.currency) && instrument.currency != pivot;
    }
    instrument.isin.is_some() || instrument.symbol.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(is_supported(
            &iref("equity", Some("FR0000121014"), None),
            "EUR"
        ));
    }

    #[test]
    fn supports_etf_with_symbol_only() {
        assert!(is_supported(&iref("etf", None, Some("CSPX.L")), "EUR"));
    }

    #[test]
    fn rejects_an_instrument_without_an_identifier() {
        assert!(!is_supported(&iref("equity", None, None), "EUR"));
    }

    #[test]
    fn supports_foreign_cash_but_not_the_pivot() {
        assert!(is_supported(&cash("CNY"), "EUR"));
        assert!(!is_supported(&cash("EUR"), "EUR"), "no EUREUR=X exists");
        assert!(
            !is_supported(&cash(""), "EUR"),
            "an unlabelled currency is unfetchable"
        );
    }

    #[test]
    fn builds_the_fx_pair_symbol() {
        assert_eq!(fx_symbol("CNY", "EUR"), "CNYEUR=X");
        assert_eq!(fx_symbol("USD", "EUR"), "USDEUR=X");
    }
}
