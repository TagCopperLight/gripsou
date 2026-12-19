use gripsou_core::crypto::EncryptionKey;
use gripsou_jobs::credentials::{open, seal};
use serde_json::{Value, json};

fn key() -> EncryptionKey {
    gripsou_core::testkit::encryption_key()
}

fn creds() -> Value {
    json!({ "access_token": "secret-token", "id_user": 42, "nested": { "a": [1, 2] } })
}

#[test]
fn credentials_round_trip() {
    let blob = seal(&key(), &creds()).unwrap();
    assert_eq!(open(&key(), &blob).unwrap(), creds());
}

#[test]
fn stored_blob_is_the_v1_envelope_without_plaintext() {
    let blob = seal(&key(), &creds()).unwrap();
    assert_eq!(blob["v"], 1);
    assert!(blob["ct"].is_string());
    assert!(!blob.to_string().contains("secret-token"));
}

#[test]
fn a_malformed_blob_is_an_error() {
    for blob in [
        json!(null),
        json!({}),
        json!({ "v": 1 }),
        json!({ "v": 1, "ct": 5 }),
        json!({ "v": 1, "ct": null }),
        json!({ "v": 1, "ct": "not base64 !!" }),
        json!({ "v": 1, "ct": "" }),
        json!({ "access_token": "plain" }),
        json!("just a string"),
    ] {
        assert!(
            open(&key(), &blob).is_err(),
            "accepted malformed blob {blob}"
        );
    }
}
