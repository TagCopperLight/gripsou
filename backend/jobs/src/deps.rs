use std::sync::Arc;
use std::time::Duration;

#[cfg(any(test, feature = "test-util"))]
use std::collections::HashMap;

use gripsou_core::crypto::EncryptionKey;
use gripsou_core::db::Db;
use gripsou_core::provider::AccountProvider;
use gripsou_core::provider_config::{ProviderConfig, Switches};
use gripsou_providers::registry::{Context, Providers};

/// A provider that never answers must not hold the connection's lock. Longer than the slowest observed sync.
const SYNC_TIME_LIMIT: Duration = Duration::from_secs(30 * 60);

pub struct Deps {
    pub key: EncryptionKey,
    context: Context,
    providers: std::sync::RwLock<Arc<Providers>>,
    pub time_limit: Duration,
}

impl Deps {
    /// Fails when the settings can't be read: every figure depends on the pivot.
    pub async fn load(db: &Db, key: EncryptionKey, public_url: String) -> Result<Deps, String> {
        use gripsou_core::logs::error_chain;
        let pivot = gripsou_core::repo::settings::base_currency(db)
            .await
            .map_err(|e| format!("base currency unreadable: {}", error_chain(&e)))?;
        let loaded = gripsou_core::repo::provider_config::load(db, &key)
            .await
            .map_err(|e| format!("provider config unreadable: {}", error_chain(&e)))?;
        for provider in &loaded.unreadable {
            tracing::error!(provider = %provider, "provider config unreadable");
        }
        let switches = gripsou_core::repo::settings::provider_switches(db)
            .await
            .map_err(|e| format!("provider switches unreadable: {}", error_chain(&e)))?;
        Ok(Deps::build(key, pivot, public_url, loaded.config, switches))
    }

    pub fn build(
        key: EncryptionKey,
        pivot: String,
        public_url: String,
        config: ProviderConfig,
        switches: Switches,
    ) -> Deps {
        let context = Context { public_url, pivot };
        Deps {
            key,
            providers: std::sync::RwLock::new(Arc::new(Providers::build(
                config, switches, &context,
            ))),
            context,
            time_limit: SYNC_TIME_LIMIT,
        }
    }

    /// A sync keeps the adapters it started with.
    pub fn providers(&self) -> Arc<Providers> {
        self.providers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn context(&self) -> &Context {
        &self.context
    }

    pub fn pivot(&self) -> &str {
        &self.context.pivot
    }

    /// The one place saved provider settings take effect.
    pub fn apply(&self, config: ProviderConfig, switches: Switches) {
        let built = Arc::new(Providers::build(config, switches, &self.context));
        *self.providers.write().unwrap_or_else(|e| e.into_inner()) = built;
    }

    pub fn apply_config(&self, config: ProviderConfig) {
        self.apply(config, self.providers().switches().clone());
    }

    pub fn apply_switches(&self, switches: Switches) {
        self.apply(self.providers().config().clone(), switches);
    }

    /// Rebuilds from the saved settings, then lets a test swap in its own adapters.
    #[cfg(any(test, feature = "test-util"))]
    pub fn set_test_providers(&self, f: impl FnOnce(Providers) -> Providers) {
        let mut slot = self.providers.write().unwrap_or_else(|e| e.into_inner());
        let current = Providers::build(
            slot.config().clone(),
            slot.switches().clone(),
            &self.context,
        );
        *slot = Arc::new(f(current));
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn set_accounts(&self, accounts: HashMap<String, Arc<dyn AccountProvider>>) {
        self.set_test_providers(|p| p.with_accounts(accounts));
    }

    pub(crate) fn account(&self, key: &str) -> Option<Arc<dyn AccountProvider>> {
        self.providers().account(key)
    }
}
