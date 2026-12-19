//! Every provider this build knows. Each adapter declares itself once (its `PROVIDER`); `PROVIDERS`
//! is the only catalog, and its order is the order a chain kind tries them in. Adding a provider
//! touches no schema.

use std::collections::HashMap;
use std::sync::Arc;

use gripsou_core::categorize::{CategorizeError, Categorizer};
use gripsou_core::provider::{AccountProvider, CompositionProvider, LogoProvider, PriceProvider};
use gripsou_core::provider_config::{ConfigField, ProviderConfig, ProviderKind, Switches};

use crate::{amundi, bnp, boursorama, brandfetch, jev, powens, yahoo};

pub struct About {
    pub key: &'static str,
    pub display_name: &'static str,
    /// The provider's own words, like its field labels.
    pub description: &'static str,
    pub fields: &'static [ConfigField],
}

#[derive(Debug, Clone)]
pub struct Context {
    pub public_url: String,
    /// The currency every sum is computed in; FX rates are quoted against it.
    pub pivot: String,
}

impl Context {
    /// The address a bank provider's console must allow as the return URL.
    pub fn callback_url(&self) -> String {
        format!(
            "{}/connections/callback",
            self.public_url.trim_end_matches('/')
        )
    }
}

/// Builds the adapter once the provider's required fields are set.
pub type Build<T> = fn(&ProviderConfig, &Context) -> Option<T>;

/// One variant per kind, holding that kind's port.
pub enum Port {
    Bank {
        build: Build<Arc<dyn AccountProvider>>,
        institution_domain: fn(&str) -> Option<&'static str>,
    },
    Prices(Build<Box<dyn PriceProvider>>),
    Composition(Build<Box<dyn CompositionProvider>>),
    Logos(Build<Box<dyn LogoProvider>>),
    Categorize {
        default_model: &'static str,
        build: fn(&ProviderConfig, &str) -> Option<Box<dyn Categorizer>>,
    },
}

pub struct Entry {
    pub about: About,
    pub port: Port,
}

impl Entry {
    pub fn key(&self) -> &'static str {
        self.about.key
    }

    pub fn kind(&self) -> ProviderKind {
        match self.port {
            Port::Bank { .. } => ProviderKind::Bank,
            Port::Prices(_) => ProviderKind::Prices,
            Port::Composition(_) => ProviderKind::Composition,
            Port::Logos(_) => ProviderKind::Logos,
            Port::Categorize { .. } => ProviderKind::Categorize,
        }
    }

    pub fn ready(&self, config: &ProviderConfig) -> bool {
        self.about
            .fields
            .iter()
            .filter(|f| f.required)
            .all(|f| config.get(self.key(), f.key).is_some())
    }
}

pub const PROVIDERS: &[&Entry] = &[
    &powens::PROVIDER,
    &yahoo::PROVIDER,
    // The issuers first: their own index data, in GICS sectors. Boursorama covers every other fund.
    &amundi::PROVIDER,
    &bnp::PROVIDER,
    &boursorama::PROVIDER,
    &brandfetch::PROVIDER,
    &jev::PROVIDER,
];

pub fn entry(key: &str) -> Option<&'static Entry> {
    PROVIDERS.iter().copied().find(|e| e.key() == key)
}

pub fn institution_domain(provider_key: &str, institution_key: &str) -> Option<&'static str> {
    match entry(provider_key)?.port {
        Port::Bank {
            institution_domain, ..
        } => institution_domain(institution_key),
        _ => None,
    }
}

/// The logo providers in use, as one chain.
#[derive(Default)]
pub struct Logos(Vec<Box<dyn LogoProvider>>);

impl Logos {
    pub fn institution(&self, provider_key: &str, institution_key: Option<&str>) -> Option<String> {
        let domain = institution_domain(provider_key, institution_key?)?;
        self.0.iter().find_map(|p| p.domain(domain))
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
        self.0.iter().find_map(|p| p.instrument(name, isin, symbol))
    }
}

/// The adapters one saved state builds: only providers in use, switched on and ready. A sync keeps
/// the snapshot it started with.
pub struct Providers {
    config: ProviderConfig,
    switches: Switches,
    accounts: HashMap<String, Arc<dyn AccountProvider>>,
    prices: Vec<Box<dyn PriceProvider>>,
    compositions: Vec<Box<dyn CompositionProvider>>,
    logos: Logos,
    categorizer: Option<&'static Entry>,
}

impl Providers {
    pub fn build(config: ProviderConfig, switches: Switches, ctx: &Context) -> Self {
        let mut p = Providers {
            accounts: HashMap::new(),
            prices: Vec::new(),
            compositions: Vec::new(),
            logos: Logos::default(),
            categorizer: None,
            config,
            switches,
        };
        for entry in PROVIDERS.iter().copied() {
            if !p.in_use(entry) {
                continue;
            }
            let built = match &entry.port {
                Port::Bank { build, .. } => build(&p.config, ctx)
                    .map(|a| p.accounts.insert(entry.key().to_string(), a))
                    .is_some(),
                Port::Prices(build) => build(&p.config, ctx).map(|a| p.prices.push(a)).is_some(),
                Port::Composition(build) => build(&p.config, ctx)
                    .map(|a| p.compositions.push(a))
                    .is_some(),
                Port::Logos(build) => build(&p.config, ctx).map(|a| p.logos.0.push(a)).is_some(),
                Port::Categorize { .. } => {
                    // Built per run, with the admin's model.
                    p.categorizer = Some(entry);
                    true
                }
            };
            if !built {
                tracing::error!(provider = entry.key(), "provider unavailable");
            }
        }
        p
    }

    #[cfg(feature = "test-util")]
    pub fn with_accounts(self, accounts: HashMap<String, Arc<dyn AccountProvider>>) -> Self {
        Self { accounts, ..self }
    }

    #[cfg(feature = "test-util")]
    pub fn with_prices(self, prices: Vec<Box<dyn PriceProvider>>) -> Self {
        Self { prices, ..self }
    }

    #[cfg(feature = "test-util")]
    pub fn with_compositions(self, compositions: Vec<Box<dyn CompositionProvider>>) -> Self {
        Self {
            compositions,
            ..self
        }
    }

    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    pub fn switches(&self) -> &Switches {
        &self.switches
    }

    pub fn is_on(&self, entry: &Entry) -> bool {
        self.switches.is_on(entry.key(), entry.kind())
    }

    pub fn in_use(&self, entry: &Entry) -> bool {
        self.is_on(entry) && entry.ready(&self.config)
    }

    /// The bank providers in use: offered for a new connection, and the only ones whose
    /// connections sync.
    pub fn banks(&self) -> impl Iterator<Item = &'static Entry> + '_ {
        PROVIDERS
            .iter()
            .copied()
            .filter(|e| self.accounts.contains_key(e.key()))
    }

    /// `None` when the provider is off or not set up: its connections don't sync.
    pub fn account(&self, key: &str) -> Option<Arc<dyn AccountProvider>> {
        self.accounts.get(key).cloned()
    }

    pub fn supports_manage(&self, key: &str) -> bool {
        self.accounts.get(key).is_some_and(|p| p.supports_manage())
    }

    pub fn prices(&self) -> &[Box<dyn PriceProvider>] {
        &self.prices
    }

    pub fn compositions(&self) -> &[Box<dyn CompositionProvider>] {
        &self.compositions
    }

    pub fn logos(&self) -> &Logos {
        &self.logos
    }

    /// The AI categoriser in use, if any.
    pub fn categorizer_entry(&self) -> Option<&'static Entry> {
        self.categorizer
    }

    /// The categoriser in use, driving `model` (blank is its default).
    pub fn categorizer(&self, model: Option<&str>) -> Option<Box<dyn Categorizer>> {
        let Port::Categorize {
            default_model,
            build,
        } = self.categorizer?.port
        else {
            return None;
        };
        let model = model.map(str::trim).filter(|m| !m.is_empty());
        build(&self.config, model.unwrap_or(default_model))
    }

    /// `None` when `key` is not a categoriser that is set up.
    pub async fn categorizer_models(
        &self,
        key: &str,
    ) -> Option<Result<Vec<String>, CategorizeError>> {
        let entry = entry(key).filter(|e| e.ready(&self.config))?;
        let Port::Categorize {
            default_model,
            build,
        } = entry.port
        else {
            return None;
        };
        Some(build(&self.config, default_model)?.models().await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context {
            public_url: "https://g.example".into(),
            pivot: "EUR".into(),
        }
    }

    fn keyed() -> ProviderConfig {
        let mut c = ProviderConfig::default();
        for (f, v) in [
            ("client_id", "id"),
            ("domain", "x.biapi.pro"),
            ("client_secret", "s"),
        ] {
            c.set("powens", f, Some(v.into()));
        }
        c.set("jev", "api_key", Some("k".into()));
        c.set("brandfetch", "client_id", Some("c".into()));
        c
    }

    #[test]
    fn keys_are_unique() {
        let mut keys: Vec<_> = PROVIDERS.iter().map(|e| e.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), PROVIDERS.len());
    }

    #[test]
    fn a_provider_is_built_once_ready_and_its_kind_default_allows() {
        let p = Providers::build(ProviderConfig::default(), Switches::default(), &ctx());
        assert!(p.account("powens").is_none());
        assert_eq!(p.prices().len(), 1);
        assert_eq!(p.compositions().len(), 3);
        assert!(p.logos.0.is_empty(), "Brandfetch needs its client id");
        assert!(p.categorizer_entry().is_none());

        let p = Providers::build(keyed(), Switches::default(), &ctx());
        assert!(p.account("powens").is_some());
        assert_eq!(p.banks().map(|e| e.key()).collect::<Vec<_>>(), ["powens"]);
        assert_eq!(p.logos.0.len(), 1);
        assert!(
            p.categorizer_entry().is_none(),
            "the AI waits for the admin"
        );
    }

    #[test]
    fn a_switched_off_provider_is_not_built() {
        let mut s = Switches::default();
        for key in [
            "powens",
            "yahoo",
            "boursorama",
            "amundi",
            "bnp",
            "brandfetch",
        ] {
            s.set(key, false);
        }
        s.set("jev", true);
        let p = Providers::build(keyed(), s, &ctx());
        assert!(p.account("powens").is_none());
        assert_eq!(p.banks().count(), 0);
        assert!(p.prices().is_empty() && p.compositions().is_empty());
        assert!(
            p.logos()
                .instrument("equity", "Apple", Some("US0378331005"), None)
                .is_none()
        );
        assert!(p.categorizer(Some("m")).is_some());
    }

    struct Fixed(Option<&'static str>);

    impl LogoProvider for Fixed {
        fn domain(&self, _: &str) -> Option<String> {
            self.0.map(str::to_string)
        }
        fn instrument(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Option<String> {
            self.0.map(str::to_string)
        }
    }

    #[test]
    fn the_logo_chain_takes_the_first_url() {
        let logos = Logos(vec![Box::new(Fixed(None)), Box::new(Fixed(Some("b")))]);
        assert_eq!(
            logos.instrument("equity", "X", None, None).as_deref(),
            Some("b")
        );
        assert_eq!(logos.instrument("cash", "Euro", None, None), None);
    }
}
