//! Brandfetch logo URLs. Brandfetch refuses a request without the client id (`client_id_required`).

use gripsou_core::provider::LogoProvider;
use gripsou_core::provider_config::ConfigField;

use crate::registry::{About, Entry, Port};

pub const PROVIDER: Entry = Entry {
    about: About {
        key: "brandfetch",
        display_name: "Brandfetch",
        description: "Logos of banks, fund issuers and listed companies.",
        fields: &[ConfigField {
            key: "client_id",
            label: "Client ID",
            secret: false,
            required: true,
        }],
    },
    port: Port::Logos(|config, _| {
        let client_id = config.get(PROVIDER.about.key, "client_id")?.to_string();
        Some(Box::new(Brandfetch { client_id }))
    }),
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

pub struct Brandfetch {
    client_id: String,
}

impl Brandfetch {
    fn url(&self, path: &str) -> String {
        format!(
            "https://cdn.brandfetch.io/{path}/fallback/404/theme/light?c={}",
            self.client_id
        )
    }
}

impl LogoProvider for Brandfetch {
    fn domain(&self, domain: &str) -> Option<String> {
        Some(self.url(domain))
    }

    fn instrument(&self, name: &str, isin: Option<&str>, symbol: Option<&str>) -> Option<String> {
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

    fn brandfetch() -> Brandfetch {
        Brandfetch {
            client_id: "cid".into(),
        }
    }

    #[test]
    fn instrument_logo_prefers_issuer_then_isin_then_ticker() {
        let l = brandfetch();
        assert_eq!(
            l.instrument(
                "AMUNDI PEA MONDE MSCI WORLD UCITS ETF ACC",
                Some("FR001400U5Q4"),
                None
            ),
            Some("https://cdn.brandfetch.io/amundi.com/fallback/404/theme/light?c=cid".into())
        );
        assert_eq!(
            l.instrument("Apple Inc.", Some("US0378331005"), Some("AAPL")),
            Some(
                "https://cdn.brandfetch.io/isin/US0378331005/fallback/404/theme/light?c=cid".into()
            )
        );
        assert_eq!(
            l.instrument("Apple Inc.", None, Some("AAPL")),
            Some("https://cdn.brandfetch.io/ticker/AAPL/fallback/404/theme/light?c=cid".into())
        );
        assert_eq!(l.instrument("Apple Inc.", None, None), None);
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
        let mut c = gripsou_core::provider_config::ProviderConfig::default();
        c.set("brandfetch", "client_id", Some("cid".into()));
        let ctx = crate::registry::Context {
            public_url: "https://g.example".into(),
            pivot: "EUR".into(),
        };
        let p = crate::registry::Providers::build(c, Default::default(), &ctx);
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
}
