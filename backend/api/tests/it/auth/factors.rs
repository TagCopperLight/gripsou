use gripsou_api::auth::factors::*;

const RFC_SECRET: &[u8] = b"12345678901234567890";

#[test]
fn totp_matches_rfc_6238_vectors() {
    assert_eq!(totp_code(RFC_SECRET, current_step(59)), "287082");
    assert_eq!(totp_code(RFC_SECRET, current_step(1111111109)), "081804");
    assert_eq!(totp_code(RFC_SECRET, current_step(1234567890)), "005924");
}

#[test]
fn match_accepts_one_step_either_side_only() {
    let now = 1234567890;
    let step = current_step(now);
    for s in [step - 1, step, step + 1] {
        assert_eq!(
            match_totp(RFC_SECRET, &totp_code(RFC_SECRET, s), now),
            Some(s)
        );
    }
    assert_eq!(
        match_totp(RFC_SECRET, &totp_code(RFC_SECRET, step + 2), now),
        None
    );
    assert_eq!(
        match_totp(RFC_SECRET, &totp_code(RFC_SECRET, step - 2), now),
        None
    );
}

#[test]
fn match_ignores_spaces_and_refuses_junk() {
    let now = 59;
    let code = totp_code(RFC_SECRET, current_step(now));
    let spaced = format!("{} {}", &code[..3], &code[3..]);
    assert!(match_totp(RFC_SECRET, &spaced, now).is_some());
    assert_eq!(match_totp(RFC_SECRET, "", now), None);
    assert_eq!(match_totp(RFC_SECRET, "12345", now), None);
    assert_eq!(match_totp(RFC_SECRET, "abcdef", now), None);
}

#[test]
fn secrets_are_160_bits_and_base32() {
    let s = new_totp_secret();
    assert_eq!(s.len(), 20);
    assert_ne!(s, new_totp_secret());
    assert_eq!(
        base32_secret(b"12345678901234567890"),
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
    );
}

#[test]
fn otpauth_uri_names_issuer_and_escapes_email() {
    let uri = otpauth_uri(RFC_SECRET, "ann+x y@t.local");
    assert!(uri.starts_with("otpauth://totp/gripsou:ann%2Bx%20y%40t.local?"));
    assert!(uri.contains("secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"));
    assert!(uri.contains("issuer=gripsou"));
}

#[test]
fn qr_is_an_svg() {
    let svg = qr_svg("otpauth://totp/x?secret=A").unwrap();
    assert!(svg.contains("<svg"));
}

#[test]
fn recovery_codes_are_ten_distinct_readable_codes() {
    let codes = new_recovery_codes().plain;
    assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
    let unique: std::collections::HashSet<_> = codes.iter().collect();
    assert_eq!(unique.len(), RECOVERY_CODE_COUNT);
    for c in &codes {
        assert_eq!(c.len(), 11);
        assert_eq!(&c[5..6], "-");
        assert!(
            c.chars()
                .all(|ch| ch == '-' || "abcdefghjkmnpqrstuvwxyz23456789".contains(ch))
        );
    }
}

#[test]
fn recovery_code_hash_ignores_case_spaces_and_dashes() {
    assert_eq!(
        hash_recovery_code("abcde-fghjk"),
        hash_recovery_code(" ABCDE FGHJK ")
    );
    assert_eq!(
        hash_recovery_code("abcde-fghjk"),
        hash_recovery_code("abcdefghjk")
    );
    assert_ne!(
        hash_recovery_code("abcde-fghjk"),
        hash_recovery_code("abcde-fghjm")
    );
}
