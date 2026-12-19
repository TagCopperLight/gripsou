use gripsou_api::config::secret;

fn set(name: &str, value: &str) {
    unsafe { std::env::set_var(name, value) }
}

#[test]
fn reads_the_file_without_its_trailing_newline() {
    let path = std::env::temp_dir().join(format!("gripsou-secret-{}", uuid::Uuid::new_v4()));
    std::fs::write(&path, "s3cret\n").unwrap();
    set("GRIPSOU_IT_FROM_FILE_FILE", path.to_str().unwrap());
    let got = secret("GRIPSOU_IT_FROM_FILE").unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(got.as_deref(), Some("s3cret"));
}

#[test]
fn falls_back_to_the_variable() {
    set("GRIPSOU_IT_PLAIN", "plain");
    assert_eq!(
        secret("GRIPSOU_IT_PLAIN").unwrap().as_deref(),
        Some("plain")
    );
    assert_eq!(secret("GRIPSOU_IT_UNSET").unwrap(), None);
}

#[test]
fn refuses_both_and_a_missing_file() {
    set("GRIPSOU_IT_BOTH", "a");
    set("GRIPSOU_IT_BOTH_FILE", "/x");
    assert!(secret("GRIPSOU_IT_BOTH").is_err());
    set("GRIPSOU_IT_MISSING_FILE", "/nonexistent/gripsou");
    assert!(secret("GRIPSOU_IT_MISSING").is_err());
}
