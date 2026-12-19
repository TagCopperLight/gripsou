use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::dto::{Composition, InstrumentRef, PricePoint, SyncResult};

#[derive(Debug, Clone, Default)]
pub struct ConnectInit {
    pub redirect_url: Option<String>,
}

pub const EXTERNAL_CONNECTION_ID: &str = "external_connection_id";

#[derive(Debug, Clone, Default)]
pub struct CompleteConnect {
    pub credentials: serde_json::Value,
    pub provider_meta: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshMode {
    Direct,
    Webhook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    Requested,
    AlreadyFresh,
}

#[derive(Debug, Clone)]
pub struct WebhookSignal {
    pub provider_connection_id: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("provider not implemented")]
    NotImplemented,
    #[error("provider error: {0}")]
    Other(String),
}

#[async_trait]
pub trait AccountProvider: Send + Sync {
    async fn connect(&self) -> Result<ConnectInit, ProviderError>;

    async fn complete_connect(
        &self,
        params: &HashMap<String, String>,
    ) -> Result<CompleteConnect, ProviderError>;

    async fn sync(&self, credentials: &serde_json::Value) -> Result<SyncResult, ProviderError>;

    fn supports_manage(&self) -> bool {
        false
    }

    async fn manage(
        &self,
        _credentials: &serde_json::Value,
        _provider_meta: &serde_json::Value,
    ) -> Result<ConnectInit, ProviderError> {
        Err(ProviderError::NotImplemented)
    }

    fn refresh_mode(&self, _provider_meta: &serde_json::Value) -> RefreshMode {
        RefreshMode::Direct
    }

    async fn request_refresh(
        &self,
        _credentials: &serde_json::Value,
        _provider_meta: &serde_json::Value,
    ) -> Result<Refresh, ProviderError> {
        Err(ProviderError::NotImplemented)
    }

    fn verify_webhook(
        &self,
        _path: &str,
        _headers: &HashMap<String, String>,
        _body: &[u8],
    ) -> Result<Option<WebhookSignal>, ProviderError> {
        Err(ProviderError::NotImplemented)
    }
}

#[async_trait]
pub trait PriceProvider: Send + Sync {
    fn key(&self) -> &str;

    fn supports(&self, instrument: &InstrumentRef) -> bool;

    async fn resolve_symbol(
        &self,
        instrument: &InstrumentRef,
    ) -> Result<Option<String>, ProviderError>;

    async fn fetch_prices(
        &self,
        symbol: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<PricePoint>, ProviderError>;
}

#[async_trait]
pub trait CompositionProvider: Send + Sync {
    fn key(&self) -> &str;

    async fn resolve_symbol(
        &self,
        instrument: &InstrumentRef,
    ) -> Result<Option<String>, ProviderError>;

    async fn fetch_composition(&self, symbol: &str) -> Result<Composition, ProviderError>;
}

pub trait LogoProvider: Send + Sync {
    fn domain(&self, domain: &str) -> Option<String>;

    fn instrument(&self, name: &str, isin: Option<&str>, symbol: Option<&str>) -> Option<String>;
}
