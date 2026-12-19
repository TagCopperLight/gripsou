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

const ISSUERS: &[(&str, &str)] = &[
    ("amundi", "amundi.com"),
    ("bnp paribas easy", "bnpparibas-am.com"),
    ("franklin", "franklintempleton.com"),
    ("global x", "globalxetfs.com"),
    ("hsbc", "hsbc.com"),
    ("invesco", "invesco.com"),
    ("ishares", "ishares.com"),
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
