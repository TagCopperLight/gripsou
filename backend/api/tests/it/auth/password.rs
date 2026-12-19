use argon2::PasswordHash;
use axum::http::StatusCode;
use gripsou_api::auth::password::{DUMMY_HASH, hash, validate_new, verify, verify_or_dummy};

#[test]
fn dummy_hash_is_a_real_argon2_hash() {
    assert!(PasswordHash::new(&DUMMY_HASH).is_ok());
}

#[test]
fn verify_or_dummy_never_accepts_a_missing_user() {
    assert!(!verify_or_dummy("gripsou-dummy-password", None));
    assert!(!verify_or_dummy("", None));
}

#[test]
fn verify_or_dummy_checks_a_real_hash() {
    let hash = hash("hunter22").unwrap();
    assert!(verify_or_dummy("hunter22", Some(&hash)));
    assert!(!verify_or_dummy("wrong", Some(&hash)));
}

#[test]
fn new_password_length_bounds() {
    assert!(validate_new(&"a".repeat(7)).is_err());
    assert!(validate_new(&"a".repeat(8)).is_ok());
    assert!(validate_new(&"a".repeat(128)).is_ok());
    assert!(validate_new(&"a".repeat(129)).is_err());
    assert!(validate_new("").is_err());
    assert!(validate_new("éééééééé").is_ok());
    let err = validate_new("short").unwrap_err();
    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    assert_eq!(err.message(), "password must be 8 to 128 characters");
}

#[test]
fn hash_then_verify_roundtrips() {
    let hash = hash("hunter2").unwrap();
    assert!(verify("hunter2", &hash));
    assert!(!verify("wrong", &hash));
}

#[test]
fn a_corrupt_stored_hash_is_not_a_match() {
    assert!(!verify("pw", "not-a-phc-string"));
}
