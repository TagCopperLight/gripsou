use gripsou_api::auth::{generate_token, hash_token};

#[test]
fn generated_tokens_are_unique_and_hash_stably() {
    let a = generate_token();
    let b = generate_token();
    assert_ne!(a, b);
    assert!(a.len() >= 40);
    assert_eq!(hash_token(&a), hash_token(&a));
    assert_eq!(hash_token(&a).len(), 32);
    assert_ne!(hash_token(&a), hash_token(&b));
}
