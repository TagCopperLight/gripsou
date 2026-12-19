//! Brandfetch logo URLs, built at read time so a change of the client id reaches every logo.

use gripsou_core::provider_config::{ConfigField, ProviderConfig};

use crate::registry::{About, institution_domain};

pub const ABOUT: About = About {
    key: "brandfetch",
    display_name: "Brandfetch",
    fields: &[ConfigField {
        key: "client_id",
        label: "Client ID",
        secret: false,
    }],
};

/// Fund brands that start an instrument's name, and their issuer's website. Brandfetch misses many
/// funds' ISINs, and when it knows one it shows the issuer's logo anyway.
const ISSUERS: &[(&str, &str)] = &[
    ("amundi", "amundi.com"),
    ("bnp paribas easy", "bnpparibas-am.com"),
    ("franklin", "franklintempleton.com"),
    ("global x", "globalxetfs.com"),
    ("hsbc", "hsbc.com"),
    ("invesco", "invesco.com"),
    ("ishares", "ishares.com"),
    // Amundi bought Lyxor and is renaming its ETFs.
    ("lyxor", "amundi.com"),
    ("spdr", "ssga.com"),
    ("ubs", "ubs.com"),
    ("vaneck", "vaneck.com"),
    ("vanguard", "vanguard.com"),
    ("wisdomtree", "wisdomtree.com"),
    ("xtrackers", "xtrackers.com"),
];

fn issuer_domain(name: &str) -> Option<&'static str> {
    let name = name.trim_start().to_lowercase();
    ISSUERS
        .iter()
        .find(|(brand, _)| {
            name.strip_prefix(brand)
                .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        })
        .map(|(_, domain)| *domain)
}

pub struct Logos {
    client_id: Option<String>,
}

impl Logos {
    pub fn new(config: &ProviderConfig) -> Self {
        Self {
            client_id: config.get(ABOUT.key, "client_id").map(str::to_string),
        }
    }

    fn url(&self, path: &str) -> String {
        let base = format!("https://cdn.brandfetch.io/{path}/fallback/404/theme/light");
        match &self.client_id {
            Some(c) => format!("{base}?c={c}"),
            None => base,
        }
    }

    pub fn institution(&self, provider_key: &str, institution_key: Option<&str>) -> Option<String> {
        institution_domain(provider_key, institution_key?).map(|d| self.url(d))
    }

    pub fn instrument(
        &self,
        kind: &str,
        name: &str,
        isin: Option<&str>,
        symbol: Option<&str>,
    ) -> Option<String> {
        if kind == "cash" {
            return None;
        }
        let path = match (issuer_domain(name), isin, symbol) {
            (Some(domain), _, _) => domain.to_string(),
            (None, Some(isin), _) => format!("isin/{isin}"),
            (None, None, Some(symbol)) => format!("ticker/{symbol}"),
            (None, None, None) => return None,
        };
        Some(self.url(&path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logos(client_id: Option<&str>) -> Logos {
        let mut c = ProviderConfig::default();
        c.set("brandfetch", "client_id", client_id.map(str::to_string));
        Logos::new(&c)
    }

    #[test]
    fn instrument_logo_prefers_issuer_then_isin_then_ticker() {
        let l = logos(None);
        assert_eq!(
            l.instrument(
                "equity",
                "AMUNDI PEA MONDE MSCI WORLD UCITS ETF ACC",
                Some("FR001400U5Q4"),
                None
            ),
            Some("https://cdn.brandfetch.io/amundi.com/fallback/404/theme/light".into())
        );
        assert_eq!(
            l.instrument("equity", "Apple Inc.", Some("US0378331005"), Some("AAPL")),
            Some("https://cdn.brandfetch.io/isin/US0378331005/fallback/404/theme/light".into())
        );
        assert_eq!(
            l.instrument("equity", "Apple Inc.", None, Some("AAPL")),
            Some("https://cdn.brandfetch.io/ticker/AAPL/fallback/404/theme/light".into())
        );
        assert_eq!(l.instrument("cash", "Euro", None, Some("EUR")), None);
        assert_eq!(l.instrument("equity", "Apple Inc.", None, None), None);
    }

    #[test]
    fn issuer_is_a_whole_brand_at_the_start_of_the_name() {
        assert_eq!(
            issuer_domain("BNP PARIBAS EASY S&P 500 UCITS ETF EUR C"),
            Some("bnpparibas-am.com")
        );
        assert_eq!(
            issuer_domain("iShares MSCI World Swap PEA"),
            Some("ishares.com")
        );
        assert_eq!(issuer_domain("Lyxor MSCI World"), Some("amundi.com"));
        assert_eq!(issuer_domain("BNP PARIBAS"), None);
        assert_eq!(issuer_domain("UBSOFT"), None);
        assert_eq!(issuer_domain("MSCI WORLD AMUNDI"), None);
    }

    #[test]
    fn institution_logo_uses_its_providers_domain_and_the_client_id() {
        let l = logos(Some("cid"));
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
    }
}
