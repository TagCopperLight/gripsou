use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use gripsou_core::provider::{AccountProvider, Refresh, RefreshMode};
use gripsou_core::provider_config::ProviderConfig;
use gripsou_providers::powens::PowensProvider;
use gripsou_providers::registry::Context;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn redirect(p: &PowensProvider) -> String {
    let url = p.connect().await.unwrap().redirect_url.unwrap();
    reqwest::Url::parse(&url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "redirect_uri")
        .map(|(_, v)| v.into_owned())
        .unwrap()
}

#[tokio::test]
async fn from_config_needs_the_three_fields_and_builds_the_redirect() {
    let ctx = |url: &str| Context {
        public_url: url.into(),
        pivot: "EUR".into(),
    };
    let mut c = ProviderConfig::default();
    c.set("powens", "client_id", Some("id".into()));
    c.set("powens", "domain", Some("x.biapi.pro".into()));
    assert!(PowensProvider::from_config(&c, &ctx("https://g.example")).is_none());
    c.set("powens", "client_secret", Some("s".into()));
    let p = PowensProvider::from_config(&c, &ctx("https://g.example/")).unwrap();
    assert_eq!(redirect(&p).await, "https://g.example/connections/callback");
    assert_eq!(redirect(&p).await, ctx("https://g.example/").callback_url());
    let meta = serde_json::json!({ "external_connection_id": "7" });
    assert_eq!(p.refresh_mode(&meta), RefreshMode::Direct);
    c.set("powens", "webhook_secret", Some("w".into()));
    let p = PowensProvider::from_config(&c, &ctx("https://g.example")).unwrap();
    assert_eq!(p.refresh_mode(&meta), RefreshMode::Webhook);
    assert_eq!(
        p.refresh_mode(&serde_json::json!({ "external_connection_id": "" })),
        RefreshMode::Direct
    );
}

#[tokio::test]
async fn a_decode_error_does_not_quote_the_value() {
    #[derive(Debug, serde::Deserialize)]
    #[allow(dead_code)]
    struct Row {
        value: i64,
    }
    let e = serde_json::from_str::<Row>(r#"{"value": "Boulangerie 12.34"}"#).unwrap_err();
    assert!(e.to_string().contains("Boulangerie"), "serde quotes it");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/2.0/auth/token/access"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "perm-abc"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"id": "Boulangerie 12.34"}"#))
        .mount(&server)
        .await;
    let p = PowensProvider::for_test(&server.uri());
    let text = p
        .complete_connect(&params(&[("code", "c")]))
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(!text.contains("Boulangerie"), "{text}");
    assert!(
        text.contains("GET /users/me decode error (Data) at line 1"),
        "{text}"
    );
}

fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn sign(secret: &str, path: &str, date: &str, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("POST.{path}.{date}.{body}").as_bytes());
    STANDARD.encode(mac.finalize().into_bytes())
}

#[tokio::test]
async fn connect_builds_webview_url_with_correct_params() {
    let p = PowensProvider::for_test("http://ignored-in-connect");
    let init = p.connect().await.unwrap();
    let url = init.redirect_url.expect("redirect_url is set");

    assert!(
        url.starts_with("https://webview.powens.com/en/connect"),
        "url={url}"
    );
    assert!(url.contains("domain=test.biapi.pro"), "url={url}");
    assert!(url.contains("client_id=test-client"), "url={url}");
    assert!(url.contains("redirect_uri="), "url={url}");
    assert!(
        !url.contains("auth_token"),
        "url must not have auth_token: {url}"
    );
}

#[tokio::test]
async fn complete_connect_exchanges_code_for_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/2.0/auth/token/access"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "perm-abc",
            "token_type": "Bearer"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": 42 })))
        .mount(&server)
        .await;

    let p = PowensProvider::for_test(&server.uri());
    let out = p
        .complete_connect(&params(&[
            ("code", "exchange-code-123"),
            ("connection_id", "99"),
        ]))
        .await
        .unwrap();
    assert_eq!(out.credentials["auth_token"], "perm-abc");
    assert_eq!(out.provider_meta["external_connection_id"], "99");
    assert_eq!(out.provider_meta["powens_user_id"], "42");
}

#[tokio::test]
async fn complete_connect_errors_without_code() {
    let server = MockServer::start().await;
    let p = PowensProvider::for_test(&server.uri());
    assert!(
        p.complete_connect(&params(&[("no_code_here", "x")]))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn complete_connect_propagates_token_exchange_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/2.0/auth/token/access"))
        .respond_with(ResponseTemplate::new(400))
        .mount(&server)
        .await;

    let p = PowensProvider::for_test(&server.uri());
    assert!(
        p.complete_connect(&params(&[("code", "bad")]))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn complete_connect_without_connection_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/2.0/auth/token/access"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "perm-abc",
            "token_type": "Bearer"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": 42 })))
        .mount(&server)
        .await;

    let p = PowensProvider::for_test(&server.uri());
    let out = p
        .complete_connect(&params(&[("code", "exchange-code-123")]))
        .await
        .unwrap();
    assert!(
        out.provider_meta.get("external_connection_id").is_none(),
        "external_connection_id should not be present"
    );
    assert_eq!(out.provider_meta["powens_user_id"], "42");
    assert_eq!(out.credentials["auth_token"], "perm-abc");
}

#[tokio::test]
async fn sync_fetches_and_maps_accounts_and_investments() {
    let server = MockServer::start().await;

    let accounts: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/powens/accounts.json")).unwrap();
    let investments: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/powens/investments.json")).unwrap();

    Mock::given(method("GET"))
        .and(path("/2.0/users/me/accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&accounts))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me/investments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&investments))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me/transactions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "transactions": [] })),
        )
        .mount(&server)
        .await;

    let p = PowensProvider::for_test(&server.uri());
    let creds = serde_json::json!({ "auth_token": "live-token" });
    let result = p.sync(&creds).await.unwrap();

    assert!(!result.accounts.is_empty(), "expected accounts");
    assert!(!result.holdings.is_empty(), "expected holdings");
}

#[tokio::test]
async fn sync_errors_on_missing_auth_token() {
    let server = MockServer::start().await;
    let p = PowensProvider::for_test(&server.uri());
    assert!(p.sync(&serde_json::json!({})).await.is_err());
}

#[tokio::test]
async fn sync_errors_on_failed_accounts_request() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me/accounts"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;

    let p = PowensProvider::for_test(&server.uri());
    let creds = serde_json::json!({ "auth_token": "bad-token" });
    assert!(p.sync(&creds).await.is_err());
}

#[test]
fn verify_webhook_accepts_valid_signature_and_returns_connection_id() {
    let p = PowensProvider::for_test_with_secret("http://x", "shh");
    let path = "/api/webhooks/powens";
    let date = "2022-06-27T11:08:52.577831Z";
    let body = r#"{"connection":{"id":99}}"#;
    let mut h = HashMap::new();
    h.insert("bi-signature-date".into(), date.into());
    h.insert("bi-signature".into(), sign("shh", path, date, body));
    let sig = p
        .verify_webhook(path, &h, body.as_bytes())
        .unwrap()
        .unwrap();
    assert_eq!(sig.provider_connection_id, "99");
}

#[test]
fn verify_webhook_rejects_bad_signature() {
    let p = PowensProvider::for_test_with_secret("http://x", "shh");
    let mut h = HashMap::new();
    h.insert("bi-signature-date".into(), "d".into());
    h.insert("bi-signature".into(), "not-the-right-sig".into());
    assert!(p.verify_webhook("/api/webhooks/powens", &h, b"{}").is_err());
}

#[test]
fn verify_webhook_ignores_body_without_connection() {
    let p = PowensProvider::for_test_with_secret("http://x", "shh");
    let path = "/api/webhooks/powens";
    let date = "d";
    let body = r#"{"user":{"id":1}}"#;
    let mut h = HashMap::new();
    h.insert("bi-signature-date".into(), date.into());
    h.insert("bi-signature".into(), sign("shh", path, date, body));
    assert!(
        p.verify_webhook(path, &h, body.as_bytes())
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn sync_populates_institution_from_connections() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me/accounts"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "accounts": [] })),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me/investments"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "investments": [] })),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me/connections"))
        .and(query_param("expand", "connector,sources"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "connections": [ { "id": 99, "connector": { "uuid": "abc-uuid-bnp", "name": "BNP Paribas" } } ]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/2.0/users/me/transactions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "transactions": [] })),
        )
        .mount(&server)
        .await;

    let p = PowensProvider::for_test(&server.uri());
    let creds = serde_json::json!({ "auth_token": "live" });
    let out = p.sync(&creds).await.unwrap();
    assert_eq!(out.institution.key, "abc-uuid-bnp");
    assert_eq!(out.institution.name, "BNP Paribas");
}

#[tokio::test]
async fn request_refresh_puts_with_psu_requested_false() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/2.0/users/me/connections/99"))
        .and(query_param("psu_requested", "false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .mount(&server)
        .await;
    let p = PowensProvider::for_test(&server.uri());
    let creds = serde_json::json!({ "auth_token": "live" });
    let meta = serde_json::json!({ "external_connection_id": "99" });
    assert_eq!(
        p.request_refresh(&creds, &meta).await.unwrap(),
        Refresh::Requested
    );
}
