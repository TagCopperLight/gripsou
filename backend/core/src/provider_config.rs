//! What the admin chose for each provider: its keys, decrypted from `app_settings.provider_config`
//! (`repo::provider_config`), and whether it is switched on (`app_settings.provider_enabled`). The
//! adapters are built from this copy.

use std::collections::BTreeMap;

use crate::text_enum::text_enum;

text_enum! {
    /// What a provider brings in, in the order Settings lists the kinds.
    pub enum ProviderKind {
        Bank = "bank",
        Prices = "prices",
        Composition = "composition",
        Logos = "logos",
        Categorize = "categorize",
    }
}

/// How the providers of one kind in use share the work (docs/DESIGN.md, Providers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Each one does its own work: every bank provider is offered.
    All,
    /// Tried in registry order until one has the data.
    Chain,
    /// At most one is on: switching one on switches the others off.
    One,
}

impl ProviderKind {
    pub const fn policy(self) -> Policy {
        match self {
            ProviderKind::Bank => Policy::All,
            ProviderKind::Prices | ProviderKind::Composition | ProviderKind::Logos => Policy::Chain,
            ProviderKind::Categorize => Policy::One,
        }
    }

    /// For a provider the admin never switched: the one of a `One` kind is the admin's pick.
    pub const fn on_by_default(self) -> bool {
        !matches!(self.policy(), Policy::One)
    }
}

/// The admin's explicit choices only: a provider missing here follows its kind's default, so a
/// provider added by a later release starts in that state with no migration.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Switches(BTreeMap<String, bool>);

impl Switches {
    pub fn is_on(&self, key: &str, kind: ProviderKind) -> bool {
        self.0.get(key).copied().unwrap_or(kind.on_by_default())
    }

    pub fn set(&mut self, key: &str, on: bool) {
        self.0.insert(key.to_string(), on);
    }
}

/// A secret is never sent back to the browser, only whether it is set. `label` is the provider's own
/// words, never translated. A provider works only once its required fields are set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigField {
    pub key: &'static str,
    pub label: &'static str,
    pub secret: bool,
    pub required: bool,
}

/// provider key → field key → value. A missing field is absent, never "".
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProviderConfig(BTreeMap<String, BTreeMap<String, String>>);

// Never shows a value: only which fields are set.
impl std::fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map()
            .entries(
                self.0
                    .iter()
                    .map(|(p, fields)| (p, fields.keys().collect::<Vec<_>>())),
            )
            .finish()
    }
}

impl ProviderConfig {
    pub fn get(&self, provider: &str, field: &str) -> Option<&str> {
        self.0.get(provider)?.get(field).map(String::as_str)
    }

    pub fn provider(&self, provider: &str) -> Option<&BTreeMap<String, String>> {
        self.0.get(provider)
    }

    /// `None` removes the field; a provider left with no field is dropped.
    pub fn set(&mut self, provider: &str, field: &str, value: Option<String>) {
        match value {
            Some(v) => {
                self.0
                    .entry(provider.to_string())
                    .or_default()
                    .insert(field.to_string(), v);
            }
            None => {
                if let Some(fields) = self.0.get_mut(provider) {
                    fields.remove(field);
                    if fields.is_empty() {
                        self.0.remove(provider);
                    }
                }
            }
        }
    }

    pub(crate) fn insert_provider(&mut self, provider: String, fields: BTreeMap<String, String>) {
        if !fields.is_empty() {
            self.0.insert(provider, fields);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_then_remove_drops_the_empty_provider() {
        let mut c = ProviderConfig::default();
        c.set("jev", "api_key", Some("k".into()));
        assert_eq!(c.get("jev", "api_key"), Some("k"));
        c.set("jev", "api_key", None);
        assert_eq!(c.provider("jev"), None);
    }

    #[test]
    fn an_unswitched_provider_follows_its_kind() {
        let mut s = Switches::default();
        assert!(s.is_on("yahoo", ProviderKind::Prices));
        assert!(!s.is_on("jev", ProviderKind::Categorize));
        s.set("yahoo", false);
        s.set("jev", true);
        assert!(!s.is_on("yahoo", ProviderKind::Prices));
        assert!(s.is_on("jev", ProviderKind::Categorize));
    }

    #[test]
    fn debug_never_shows_values() {
        let mut c = ProviderConfig::default();
        c.set("powens", "client_secret", Some("hunter2".into()));
        let s = format!("{c:?}");
        assert!(s.contains("client_secret") && !s.contains("hunter2"), "{s}");
    }
}
