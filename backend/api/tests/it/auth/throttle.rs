use gripsou_api::auth::throttle::{Account, Blocked, Reason, Throttles};
use std::time::{Duration, Instant};
use uuid::Uuid;

const MIN: Duration = Duration::from_secs(60);

fn email(e: &str) -> Account<'_> {
    Account::Email(e)
}

fn fail(t: &Throttles, e: &str, ip: &str, now: Instant, times: u32) {
    for _ in 0..times {
        let _ = t.password(email(e), ip, now).expect("attempt let through");
    }
}

fn succeed(t: &Throttles, e: &str, ip: &str, now: Instant) {
    t.password(email(e), ip, now)
        .expect("attempt let through")
        .succeeded();
}

fn refused(t: &Throttles, e: &str, ip: &str, now: Instant) -> Blocked {
    t.password(email(e), ip, now).err().expect("refused")
}

fn let_through(t: &Throttles, e: &str, ip: &str, now: Instant) -> bool {
    t.password(email(e), ip, now).is_ok()
}

#[test]
fn four_failures_are_free_the_fifth_starts_a_one_minute_wait() {
    let t = Throttles::default();
    let now = Instant::now();
    fail(&t, "a@t.local", "1.1.1.1", now, 4);
    fail(&t, "a@t.local", "1.1.1.1", now, 1);
    let b = refused(&t, "a@t.local", "1.1.1.1", now);
    assert_eq!(b.reason, Reason::Account);
    assert_eq!(b.retry_after, MIN);
    assert_eq!(b.retry_after_secs(), 60);
    assert!(let_through(&t, "a@t.local", "1.1.1.1", now + MIN));
}

#[test]
fn waits_double_and_cap_at_fifteen_minutes() {
    let t = Throttles::default();
    let mut now = Instant::now();
    fail(&t, "a@t.local", "ip", now, 4);
    for expected in [1, 2, 4, 8, 15, 15] {
        fail(&t, "a@t.local", "ip", now, 1);
        let b = refused(&t, "a@t.local", "ip", now);
        assert_eq!(b.retry_after, MIN * expected);
        now += b.retry_after;
    }
}

#[test]
fn a_refused_attempt_is_not_counted() {
    let t = Throttles::default();
    let now = Instant::now();
    fail(&t, "a@t.local", "ip", now, 5);
    for _ in 0..10 {
        refused(&t, "a@t.local", "ip", now);
    }
    fail(&t, "a@t.local", "ip", now + MIN, 1);
    let b = refused(&t, "a@t.local", "ip", now + MIN);
    assert_eq!(b.retry_after, MIN * 2);
}

#[test]
fn only_the_first_refusal_of_each_wait_is_flagged() {
    let t = Throttles::default();
    let now = Instant::now();
    fail(&t, "a@t.local", "ip", now, 5);
    assert!(refused(&t, "a@t.local", "ip", now).first_refusal);
    for _ in 0..3 {
        assert!(!refused(&t, "a@t.local", "ip", now).first_refusal);
    }
    fail(&t, "a@t.local", "ip", now + MIN, 1);
    assert!(refused(&t, "a@t.local", "ip", now + MIN).first_refusal);
    assert!(!refused(&t, "a@t.local", "ip", now + MIN).first_refusal);
}

#[test]
fn an_email_key_ignores_case_and_surrounding_spaces() {
    let t = Throttles::default();
    let now = Instant::now();
    fail(&t, " A@T.local ", "ip", now, 5);
    assert!(t.password(email("a@t.local"), "ip", now).is_err());
}

#[test]
fn success_clears_the_account() {
    let t = Throttles::default();
    let now = Instant::now();
    fail(&t, "a@t.local", "ip", now, 4);
    succeed(&t, "a@t.local", "ip", now);
    fail(&t, "a@t.local", "ip", now, 4);
    assert!(let_through(&t, "a@t.local", "ip", now));
}

#[test]
fn a_correct_fifth_attempt_is_not_left_waiting() {
    let t = Throttles::default();
    let now = Instant::now();
    fail(&t, "a@t.local", "ip", now, 4);
    succeed(&t, "a@t.local", "ip", now);
    assert!(let_through(&t, "a@t.local", "ip", now));
}

#[test]
fn failures_older_than_the_window_are_forgotten() {
    let t = Throttles::default();
    let now = Instant::now();
    fail(&t, "a@t.local", "ip", now, 4);
    let later = now + Duration::from_secs(15 * 60 + 1);
    fail(&t, "a@t.local", "ip", later, 1);
    assert!(let_through(&t, "a@t.local", "ip", later));
}

#[test]
fn one_ip_trying_many_accounts_is_stopped_after_thirty() {
    let t = Throttles::default();
    let now = Instant::now();
    for i in 0..29 {
        fail(&t, &format!("u{i}@t.local"), "6.6.6.6", now, 1);
    }
    fail(&t, "u29@t.local", "6.6.6.6", now, 1);
    let b = refused(&t, "fresh@t.local", "6.6.6.6", now);
    assert_eq!(b.reason, Reason::Ip);
    assert_eq!(b.retry_after, MIN * 15);
    succeed(&t, "fresh@t.local", "7.7.7.7", now);
    assert!(t.password(email("fresh@t.local"), "6.6.6.6", now).is_err());
}

#[test]
fn a_success_gives_back_its_ip_attempt() {
    let t = Throttles::default();
    let now = Instant::now();
    for i in 0..28 {
        fail(&t, &format!("u{i}@t.local"), "6.6.6.6", now, 1);
    }
    succeed(&t, "me@t.local", "6.6.6.6", now);
    fail(&t, "u28@t.local", "6.6.6.6", now, 1);
    fail(&t, "u29@t.local", "6.6.6.6", now, 1);
    assert!(!let_through(&t, "fresh@t.local", "6.6.6.6", now));
}

#[test]
fn a_correct_thirtieth_attempt_does_not_block_its_ip() {
    let t = Throttles::default();
    let now = Instant::now();
    for i in 0..29 {
        fail(&t, &format!("u{i}@t.local"), "6.6.6.6", now, 1);
    }
    succeed(&t, "me@t.local", "6.6.6.6", now);
    assert!(let_through(&t, "fresh@t.local", "6.6.6.6", now));
}

#[test]
fn passkey_attempts_count_on_the_ip_and_a_sign_in_gives_one_back() {
    let t = Throttles::default();
    let now = Instant::now();
    for _ in 0..30 {
        t.passkey_options("1.2.3.4", now).unwrap();
    }
    assert!(t.passkey_options("1.2.3.4", now).is_err());
    assert!(
        t.password(email("a@t.local"), "1.2.3.4", now).is_err(),
        "same IP limit as passwords"
    );
    let t = Throttles::default();
    for _ in 0..29 {
        t.passkey_options("1.2.3.4", now).unwrap();
    }
    t.passkey_signed_in("1.2.3.4");
    t.passkey_options("1.2.3.4", now).unwrap();
    t.passkey_options("1.2.3.4", now)
        .expect("the refund made room for one more");
}

#[test]
fn second_factor_waits_grow_to_an_hour_and_stay_there() {
    let t = Throttles::default();
    let u = Uuid::new_v4();
    let mut now = Instant::now();
    for _ in 0..4 {
        let _ = t.setup_code(u, now).expect("free failure");
    }
    for expected in [1, 2, 4, 8, 15, 30, 60, 60, 60] {
        let _ = t.setup_code(u, now).expect("let through");
        let b = t.setup_code(u, now).err().unwrap();
        assert_eq!(b.reason, Reason::SecondFactor);
        assert_eq!(b.reason.as_str(), "second_factor");
        assert_eq!(b.retry_after, MIN * expected);
        now += b.retry_after;
    }
}

#[test]
fn second_factor_failures_twenty_minutes_apart_are_remembered() {
    let t = Throttles::default();
    let u = Uuid::new_v4();
    let mut now = Instant::now();
    for _ in 0..4 {
        let _ = t.setup_code(u, now).expect("free failure");
        now += MIN * 20;
    }
    let _ = t.setup_code(u, now).expect("fifth let through");
    let b = t.setup_code(u, now).err().unwrap();
    assert_eq!(b.retry_after, MIN);
    let later = now + Duration::from_secs(24 * 3600 + 1);
    let _ = t.setup_code(u, later).expect("forgotten");
    let _ = t.setup_code(u, later).expect("still free");
}

#[test]
fn second_factor_success_clears_the_account() {
    let t = Throttles::default();
    let u = Uuid::new_v4();
    let now = Instant::now();
    for _ in 0..4 {
        let _ = t.setup_code(u, now).unwrap();
    }
    t.setup_code(u, now).unwrap().succeeded();
    for _ in 0..5 {
        let _ = t.setup_code(u, now).expect("cleared");
    }
}

#[test]
fn login_codes_count_the_ip_and_not_the_password_account() {
    let t = Throttles::default();
    let u = Uuid::new_v4();
    let now = Instant::now();
    for _ in 0..5 {
        let _ = t.login_code(u, "ip", now).unwrap();
    }
    let b = t.login_code(u, "ip", now).err().unwrap();
    assert_eq!(b.reason, Reason::SecondFactor);
    let _ = t.password(Account::User(u), "ip", now).expect("not slowed");
    for i in 0..24 {
        fail(&t, &format!("u{i}@t.local"), "ip", now, 1);
    }
    assert_eq!(refused(&t, "fresh@t.local", "ip", now).reason, Reason::Ip);
}

#[test]
fn login_codes_are_refused_while_the_ip_waits() {
    let t = Throttles::default();
    let now = Instant::now();
    for i in 0..30 {
        fail(&t, &format!("u{i}@t.local"), "6.6.6.6", now, 1);
    }
    let u = Uuid::new_v4();
    let b = t.login_code(u, "6.6.6.6", now).err().unwrap();
    assert_eq!(b.reason, Reason::Ip);
    for _ in 0..5 {
        let _ = t.login_code(u, "7.7.7.7", now).expect("not counted");
    }
}

#[test]
fn a_right_login_code_clears_both_accounts_and_refunds_the_ip() {
    let t = Throttles::default();
    let u = Uuid::new_v4();
    let now = Instant::now();
    let _ = t.password(Account::User(u), "ip", now).unwrap();
    let _ = t.login_code(u, "ip", now).unwrap();
    t.login_code(u, "ip", now).unwrap().succeeded();
    for _ in 0..5 {
        let _ = t.login_code(u, "7.7.7.7", now).expect("codes cleared");
        let _ = t
            .password(Account::User(u), "8.8.8.8", now)
            .expect("password cleared");
    }
    for i in 0..28 {
        fail(&t, &format!("u{i}@t.local"), "ip", now, 1);
    }
    assert_eq!(refused(&t, "fresh@t.local", "ip", now).reason, Reason::Ip);
}

#[test]
fn retry_after_secs_rounds_up() {
    let b = Blocked {
        retry_after: Duration::from_millis(1500),
        reason: Reason::Ip,
        first_refusal: true,
    };
    assert_eq!(b.retry_after_secs(), 2);
    let b = Blocked {
        retry_after: Duration::from_millis(1),
        reason: Reason::Ip,
        first_refusal: true,
    };
    assert_eq!(b.retry_after_secs(), 1);
}
