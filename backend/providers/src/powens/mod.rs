mod institutions;
mod map;
mod model;

#[cfg(feature = "test-util")]
pub mod testing {
    pub mod map {
        pub use crate::powens::map::*;
    }
    pub mod model {
        pub use crate::powens::model::*;
    }
}

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use gripsou_core::dto::SyncResult;
use gripsou_core::provider::{
    AccountProvider, CompleteConnect, ConnectInit, EXTERNAL_CONNECTION_ID, ProviderError, Refresh,
    RefreshMode,
};
use gripsou_core::provider_config::{ConfigField, ProviderConfig};

use crate::registry::{About, Context, Entry, Port};

pub struct PowensProvider {
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) redirect_uri: String,
    pub(crate) domain: String,
    pub(crate) origin: String,
    pub(crate) http: reqwest::Client,
    pub(crate) webhook_secret: Option<String>,
}

const PAGE_LIMIT: usize = 1000;
const MAX_PAGES: usize = 100;

pub(crate) trait ListPage: serde::de::DeserializeOwned {
    type Item;
    fn into_parts(self) -> (Vec<Self::Item>, Option<String>);
}

impl ListPage for model::TransactionsResponse {
    type Item = model::PowensTransaction;
    fn into_parts(self) -> (Vec<Self::Item>, Option<String>) {
        (self.transactions, self.links.next.map(|l| l.href))
    }
}

impl ListPage for model::AccountsResponse {
    type Item = model::BankAccount;
    fn into_parts(self) -> (Vec<Self::Item>, Option<String>) {
        (self.accounts, self.links.next.map(|l| l.href))
    }
}

impl ListPage for model::InvestmentsResponse {
    type Item = model::Investment;
    fn into_parts(self) -> (Vec<Self::Item>, Option<String>) {
        (self.investments, self.links.next.map(|l| l.href))
    }
}

const WEBVIEW: &str = "https://webview.powens.com/en";

#[derive(serde::Serialize, serde::Deserialize)]
struct Credentials {
    auth_token: String,
}

impl Credentials {
    fn parse(stored: &serde_json::Value) -> Result<Self, ProviderError> {
        serde_json::from_value(stored.clone())
            .map_err(|_| ProviderError::Other("missing Powens auth token in credentials".into()))
    }
}

async fn transport(
    req: reqwest::RequestBuilder,
    what: &str,
) -> Result<reqwest::Response, ProviderError> {
    req.send().await.map_err(|e| {
        ProviderError::Other(format!(
            "{what} failed: {}",
            gripsou_core::logs::error_chain(&e)
        ))
    })
}

fn success(resp: reqwest::Response, what: &str) -> Result<reqwest::Response, ProviderError> {
    if !resp.status().is_success() {
        return Err(ProviderError::Other(format!(
            "{what} failed: {}",
            resp.status()
        )));
    }
    Ok(resp)
}

async fn send(
    req: reqwest::RequestBuilder,
    what: &str,
) -> Result<reqwest::Response, ProviderError> {
    success(transport(req, what).await?, what)
}

async fn send_json<T: serde::de::DeserializeOwned>(
    req: reqwest::RequestBuilder,
    what: &str,
) -> Result<T, ProviderError> {
    crate::read_json(send(req, what).await?, what)
        .await
        .map_err(ProviderError::Other)
}

pub const PROVIDER: Entry = Entry {
    about: About {
        key: "powens",
        display_name: "Powens",
        description: "European bank & brokerage aggregation. Connects checking, savings, PEA and brokerage accounts.",
        fields: &[
            ConfigField {
                key: "client_id",
                label: "Client ID",
                secret: false,
                required: true,
            },
            ConfigField {
                key: "domain",
                label: "Domain",
                secret: false,
                required: true,
            },
            ConfigField {
                key: "client_secret",
                label: "Client secret",
                secret: true,
                required: true,
            },
            ConfigField {
                key: "webhook_secret",
                label: "Webhook secret",
                secret: true,
                required: false,
            },
        ],
    },
    port: Port::Bank {
        build: |config, ctx| {
            PowensProvider::from_config(config, ctx)
                .map(|p| Arc::new(p) as Arc<dyn AccountProvider>)
        },
        institution_domain: institutions::domain,
    },
};

impl PowensProvider {
    pub fn from_config(config: &ProviderConfig, ctx: &Context) -> Option<Self> {
        let get = |f| config.get(PROVIDER.about.key, f).map(str::to_string);
        let domain = get("domain")?;
        Some(Self {
            client_id: get("client_id")?,
            client_secret: get("client_secret")?,
            redirect_uri: ctx.callback_url(),
            origin: format!("https://{domain}"),
            domain,
            http: reqwest::Client::new(),
            webhook_secret: get("webhook_secret"),
        })
    }

    pub(crate) fn api_url(&self, path: &str) -> String {
        format!("{}/2.0/{}", self.origin, path.trim_start_matches('/'))
    }

    #[cfg(feature = "test-util")]
    pub fn for_test(base_url: &str) -> Self {
        Self {
            client_id: "test-client".into(),
            client_secret: "test-secret".into(),
            redirect_uri: "https://gripsou.test/connections/callback".into(),
            domain: "test.biapi.pro".into(),
            origin: base_url.to_string(),
            http: reqwest::Client::new(),
            webhook_secret: None,
        }
    }

    #[cfg(feature = "test-util")]
    pub fn for_test_with_secret(base_url: &str, secret: &str) -> Self {
        let mut p = Self::for_test(base_url);
        p.webhook_secret = Some(secret.to_string());
        p
    }

    async fn fetch_all<P: ListPage>(
        &self,
        auth_token: &str,
        endpoint: &str,
    ) -> Result<Vec<P::Item>, ProviderError> {
        let base = self.api_url(&format!("{endpoint}?limit={PAGE_LIMIT}"));
        let mut url = base.clone();
        let mut all: Vec<P::Item> = Vec::new();

        for _ in 0..MAX_PAGES {
            let req = self.http.get(&url).bearer_auth(auth_token);
            let page: P = send_json(req, &format!("GET {endpoint}")).await?;
            let (items, next) = page.into_parts();
            let full_page = items.len() >= PAGE_LIMIT;
            all.extend(items);
            match next {
                Some(href) => url = href,
                None if full_page => url = format!("{base}&offset={}", all.len()),
                None => return Ok(all),
            }
        }

        Err(ProviderError::Other(format!(
            "GET {endpoint}: pagination did not terminate after {MAX_PAGES} pages ({} rows); \
             refusing to ingest a partial view",
            all.len()
        )))
    }

    async fn connections_for_sync(&self, auth_token: &str) -> Vec<model::Connection> {
        let req = self
            .http
            .get(self.api_url("/users/me/connections?expand=connector,sources"))
            .bearer_auth(auth_token);
        match send_json::<model::ConnectionsResponse>(req, "GET /users/me/connections").await {
            Ok(r) => r.connections,
            Err(e) => {
                tracing::warn!(
                    error = %gripsou_core::logs::error_chain(&e),
                    "institution lookup failed"
                );
                Vec::new()
            }
        }
    }
}

#[async_trait]
impl AccountProvider for PowensProvider {
    async fn connect(&self) -> Result<ConnectInit, ProviderError> {
        let mut url = reqwest::Url::parse(&format!("{WEBVIEW}/connect")).expect("static URL");
        url.query_pairs_mut().extend_pairs([
            ("domain", self.domain.as_str()),
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", self.redirect_uri.as_str()),
        ]);
        Ok(ConnectInit {
            redirect_url: Some(url.to_string()),
        })
    }

    async fn complete_connect(
        &self,
        params: &HashMap<String, String>,
    ) -> Result<CompleteConnect, ProviderError> {
        #[derive(serde::Deserialize)]
        struct TokenAccessResponse {
            access_token: String,
        }

        #[derive(serde::Deserialize)]
        struct Me {
            id: i64,
        }

        let code = params
            .get("code")
            .ok_or_else(|| ProviderError::Other("missing 'code' in Powens callback".into()))?;

        let token: TokenAccessResponse = send_json(
            self.http.post(self.api_url("/auth/token/access")).form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
                ("code", code),
            ]),
            "POST /auth/token/access",
        )
        .await?;

        let me: Me = send_json(
            self.http
                .get(self.api_url("/users/me"))
                .bearer_auth(&token.access_token),
            "GET /users/me",
        )
        .await?;

        let mut provider_meta = serde_json::json!({ "powens_user_id": me.id.to_string() });
        if let Some(cid) = params.get("connection_id") {
            provider_meta[EXTERNAL_CONNECTION_ID] = serde_json::Value::String(cid.clone());
        }

        Ok(CompleteConnect {
            credentials: serde_json::to_value(Credentials {
                auth_token: token.access_token,
            })
            .expect("plain struct"),
            provider_meta,
        })
    }

    async fn sync(&self, credentials: &serde_json::Value) -> Result<SyncResult, ProviderError> {
        let Credentials { auth_token } = Credentials::parse(credentials)?;

        let accounts = self
            .fetch_all::<model::AccountsResponse>(&auth_token, "/users/me/accounts")
            .await?;
        let investments = self
            .fetch_all::<model::InvestmentsResponse>(&auth_token, "/users/me/investments")
            .await?;
        let connections = self.connections_for_sync(&auth_token).await;

        let transactions = self
            .fetch_all::<model::TransactionsResponse>(&auth_token, "/users/me/transactions")
            .await?;

        Ok(map::map_sync(
            &accounts,
            &investments,
            &transactions,
            &connections,
        ))
    }

    fn supports_manage(&self) -> bool {
        true
    }

    async fn manage(
        &self,
        credentials: &serde_json::Value,
        provider_meta: &serde_json::Value,
    ) -> Result<ConnectInit, ProviderError> {
        let Credentials { auth_token } = Credentials::parse(credentials)?;
        let connections: model::ConnectionsResponse = send_json(
            self.http
                .get(self.api_url("/users/me/connections"))
                .bearer_auth(&auth_token),
            "GET /users/me/connections",
        )
        .await?;
        let stored_id = provider_meta[EXTERNAL_CONNECTION_ID].as_str();
        let connection = match stored_id {
            Some(id) => connections
                .connections
                .iter()
                .find(|c| c.id.to_string() == id),
            None if connections.connections.len() == 1 => connections.connections.first(),
            None => None,
        }
        .ok_or_else(|| {
            ProviderError::Other("unable to identify the Powens connection to manage".into())
        })?;
        #[derive(serde::Deserialize)]
        struct AccessCode {
            code: String,
        }
        let code: AccessCode = send_json(
            self.http
                .get(self.api_url("/auth/token/code"))
                .query(&[("type", "singleAccess")])
                .bearer_auth(&auth_token),
            "GET /auth/token/code",
        )
        .await?;
        let mut url = reqwest::Url::parse(&format!("{WEBVIEW}/manage")).expect("static URL");
        url.query_pairs_mut().extend_pairs([
            ("domain", self.domain.as_str()),
            ("client_id", self.client_id.as_str()),
            ("code", code.code.as_str()),
            ("connection_id", &connection.id.to_string()),
        ]);
        Ok(ConnectInit {
            redirect_url: Some(url.to_string()),
        })
    }

    fn refresh_mode(&self, provider_meta: &serde_json::Value) -> RefreshMode {
        let known = provider_meta[EXTERNAL_CONNECTION_ID]
            .as_str()
            .is_some_and(|id| !id.is_empty());
        if self.webhook_secret.is_some() && known {
            RefreshMode::Webhook
        } else {
            RefreshMode::Direct
        }
    }

    async fn request_refresh(
        &self,
        credentials: &serde_json::Value,
        provider_meta: &serde_json::Value,
    ) -> Result<Refresh, ProviderError> {
        let Credentials { auth_token } = Credentials::parse(credentials)?;
        let cid = provider_meta[EXTERNAL_CONNECTION_ID]
            .as_str()
            .ok_or_else(|| ProviderError::Other(format!("missing {EXTERNAL_CONNECTION_ID}")))?;
        let what = "PUT /users/me/connections";
        let req = self
            .http
            .put(self.api_url(&format!("/users/me/connections/{cid}")))
            .bearer_auth(&auth_token)
            .query(&[("psu_requested", "false")]);
        let resp = transport(req, what).await?;
        if resp.status() == reqwest::StatusCode::CONFLICT {
            return Ok(Refresh::AlreadyFresh);
        }
        success(resp, what)?;
        Ok(Refresh::Requested)
    }

    fn verify_webhook(
        &self,
        path: &str,
        headers: &HashMap<String, String>,
        body: &[u8],
    ) -> Result<Option<gripsou_core::provider::WebhookSignal>, ProviderError> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use hmac::{Hmac, Mac};
        use sha2::Sha256;

        let secret = self
            .webhook_secret
            .as_ref()
            .ok_or_else(|| ProviderError::Other("webhook secret not configured".into()))?;
        let date = headers
            .get("bi-signature-date")
            .ok_or_else(|| ProviderError::Other("missing BI-Signature-Date".into()))?;
        let given = headers
            .get("bi-signature")
            .ok_or_else(|| ProviderError::Other("missing BI-Signature".into()))?;

        let body_str = std::str::from_utf8(body)
            .map_err(|_| ProviderError::Other("non-utf8 webhook body".into()))?;
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?;
        mac.update(format!("POST.{path}.{date}.{body_str}").as_bytes());
        let expected = STANDARD.encode(mac.finalize().into_bytes());

        let given_bytes = STANDARD.decode(given).unwrap_or_default();
        let expected_bytes = STANDARD.decode(&expected).unwrap_or_default();
        if given_bytes.is_empty() || given_bytes != expected_bytes {
            return Err(ProviderError::Other("bad webhook signature".into()));
        }

        let env: model::WebhookEnvelope = serde_json::from_slice(body)
            .map_err(|e| ProviderError::Other(crate::json_decode_error("webhook", &e)))?;
        Ok(env
            .connection
            .map(|c| gripsou_core::provider::WebhookSignal {
                provider_connection_id: c.id.to_string(),
            }))
    }
}
