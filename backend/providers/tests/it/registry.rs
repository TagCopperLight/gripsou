use gripsou_core::provider_config::{ProviderConfig, Switches};
use gripsou_providers::registry::{Context, PROVIDERS, Providers};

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

fn has_logos(p: &Providers) -> bool {
    p.logos()
        .instrument("equity", "Apple", Some("US0378331005"), None)
        .is_some()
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
    assert!(!has_logos(&p), "Brandfetch needs its client id");
    assert!(p.categorizer_entry().is_none());

    let p = Providers::build(keyed(), Switches::default(), &ctx());
    assert!(p.account("powens").is_some());
    assert_eq!(p.banks().map(|e| e.key()).collect::<Vec<_>>(), ["powens"]);
    assert!(has_logos(&p));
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
    assert!(!has_logos(&p));
    assert!(p.categorizer(Some("m")).is_some());
}
