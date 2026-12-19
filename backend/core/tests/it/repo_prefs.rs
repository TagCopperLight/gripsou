use gripsou_core::repo::prefs::{DisplayPrefs, UserPrefs, valid_currency};

#[test]
fn an_empty_object_reads_back_whole() {
    let p: DisplayPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(p.ui_language, "en");
    assert_eq!(p.number_decimal_sep, ",");
    assert!(!p.show_checked);
}

#[test]
fn the_api_object_is_flat_and_camel_case() {
    let p = UserPrefs {
        display: DisplayPrefs::default(),
        currency: "CNY".into(),
        time_zone: "UTC".into(),
        budget_ai_enabled: true,
        budget_ai_threshold: 65,
    };
    let json = serde_json::to_value(&p).unwrap();
    assert_eq!(json["currency"], "CNY");
    assert_eq!(json["budgetAiThreshold"], 65);
    assert_eq!(json["uiLanguage"], "en");
    let back: UserPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back.time_zone, "UTC");
}

#[test]
fn currency_codes_are_three_capitals() {
    assert!(valid_currency("USD"));
    assert!(!valid_currency("usd"));
    assert!(!valid_currency("EURO"));
}
