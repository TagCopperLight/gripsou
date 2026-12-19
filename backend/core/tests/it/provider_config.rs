use gripsou_core::provider_config::{ProviderConfig, ProviderKind, Switches};
use gripsou_core::repo::provider_config::{load, set_field};
use gripsou_core::testkit;
use sqlx::PgPool;

#[gripsou_core::testkit::db_test]
async fn values_round_trip_encrypted(pool: PgPool) {
    let key = testkit::encryption_key();
    set_field(&pool, &key, "powens", "client_secret", Some("s3cret-value"))
        .await
        .unwrap();
    let c = set_field(&pool, &key, "powens", "domain", Some("x.biapi.pro"))
        .await
        .unwrap();
    assert_eq!(c.get("powens", "client_secret"), Some("s3cret-value"));
    assert_eq!(c.get("powens", "domain"), Some("x.biapi.pro"));

    let raw: String =
        sqlx::query_scalar("select provider_config::text from app_settings where id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        !raw.contains("s3cret-value") && !raw.contains("x.biapi.pro"),
        "stored in clear: {raw}"
    );

    let loaded = load(&pool, &key).await.unwrap();
    assert_eq!(loaded.config, c);
    assert!(loaded.unreadable.is_empty());
}

#[gripsou_core::testkit::db_test]
async fn none_removes_the_field(pool: PgPool) {
    let key = testkit::encryption_key();
    set_field(&pool, &key, "jev", "api_key", Some("k"))
        .await
        .unwrap();
    let c = set_field(&pool, &key, "jev", "api_key", None)
        .await
        .unwrap();
    assert_eq!(c.provider("jev"), None);
    let raw: String =
        sqlx::query_scalar("select provider_config::text from app_settings where id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(raw, "{}");
}

#[gripsou_core::testkit::db_test]
async fn a_bundle_under_another_key_is_reported_not_fatal(pool: PgPool) {
    set_field(
        &pool,
        &testkit::encryption_key(),
        "jev",
        "api_key",
        Some("k"),
    )
    .await
    .unwrap();
    let other = gripsou_core::crypto::EncryptionKey::parse(Some(&"b".repeat(64))).unwrap();
    let loaded = load(&pool, &other).await.unwrap();
    assert_eq!(loaded.config.provider("jev"), None);
    assert_eq!(loaded.unreadable, vec!["jev".to_string()]);
    let c = set_field(&pool, &other, "jev", "api_key", Some("k2"))
        .await
        .unwrap();
    assert_eq!(c.get("jev", "api_key"), Some("k2"));
}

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
