use gripsou_core::crypto::EncryptionKey;

const GOOD: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

fn key(c: &str) -> EncryptionKey {
    EncryptionKey::parse(Some(&c.repeat(64))).unwrap()
}

#[test]
fn roundtrip_recovers_plaintext() {
    let ct = key("a").encrypt(b"gripsou credentials").unwrap();
    assert_eq!(key("a").decrypt(&ct).unwrap(), b"gripsou credentials");
}

#[test]
fn two_encryptions_differ_nonce() {
    let ct1 = key("a").encrypt(b"same").unwrap();
    let ct2 = key("a").encrypt(b"same").unwrap();
    assert_ne!(ct1, ct2);
}

#[test]
fn wrong_key_fails() {
    let ct = key("a").encrypt(b"secret").unwrap();
    assert!(key("b").decrypt(&ct).is_err());
}

#[test]
fn bad_base64_fails() {
    assert!(key("a").decrypt("not!valid!base64!!!").is_err());
}

#[test]
fn a_malformed_key_is_refused_without_its_value() {
    let zz = "zz".repeat(32);
    for raw in ["short", "not-a-hex-key-value", &zz, &format!("{GOOD}00")] {
        let err = EncryptionKey::parse(Some(raw)).err().unwrap();
        assert!(err.contains("not a valid key"), "{err}");
        assert!(!err.contains(raw));
    }
}
