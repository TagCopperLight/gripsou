use gripsou_core::provider_config::{ProviderConfig, Switches};

#[test]
fn saved_settings_apply_without_restart() {
    let deps = gripsou_jobs::testing::deps();
    assert!(deps.providers().account("powens").is_none());

    let mut c = ProviderConfig::default();
    for (f, v) in [
        ("client_id", "id"),
        ("domain", "x.biapi.pro"),
        ("client_secret", "s"),
    ] {
        c.set("powens", f, Some(v.into()));
    }
    c.set("jev", "api_key", Some("k".into()));
    deps.apply_config(c.clone());
    assert!(deps.providers().account("powens").is_some());
    assert!(
        deps.providers().categorizer_entry().is_none(),
        "the AI waits for the admin"
    );

    let mut s = Switches::default();
    s.set("jev", true);
    s.set("yahoo", false);
    deps.apply_switches(s);
    assert_eq!(
        deps.providers().categorizer_entry().map(|e| e.key()),
        Some("jev")
    );
    assert!(deps.providers().prices().is_empty());
    assert!(deps.providers().account("powens").is_some(), "keys kept");

    c.set("powens", "client_secret", None);
    deps.apply_config(c);
    assert!(deps.providers().account("powens").is_none());
    assert!(deps.providers().prices().is_empty(), "switches kept");
}
