use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use uuid::Uuid;

const MIN: Duration = Duration::from_secs(60);
const PRUNE_ABOVE: usize = 10_000;

pub struct Policy {
    pub window: Duration,
    pub free_failures: u32,
    pub waits: &'static [Duration],
    pub reason: Reason,
}

pub const PASSWORD: Policy = Policy {
    window: Duration::from_secs(15 * 60),
    free_failures: 5,
    waits: &[
        MIN,
        Duration::from_secs(2 * 60),
        Duration::from_secs(4 * 60),
        Duration::from_secs(8 * 60),
        Duration::from_secs(15 * 60),
    ],
    reason: Reason::Account,
};

pub const IP: Policy = Policy {
    window: Duration::from_secs(15 * 60),
    free_failures: 30,
    waits: &[Duration::from_secs(15 * 60)],
    reason: Reason::Ip,
};

pub const SECOND_FACTOR: Policy = Policy {
    window: Duration::from_secs(24 * 3600),
    free_failures: 5,
    waits: &[
        MIN,
        Duration::from_secs(2 * 60),
        Duration::from_secs(4 * 60),
        Duration::from_secs(8 * 60),
        Duration::from_secs(15 * 60),
        Duration::from_secs(30 * 60),
        Duration::from_secs(60 * 60),
    ],
    reason: Reason::SecondFactor,
};

impl Policy {
    fn wait_after(&self, n: u32) -> Option<Duration> {
        let past = n.checked_sub(self.free_failures)?;
        let i = (past as usize).min(self.waits.len() - 1);
        Some(self.waits[i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Account,
    Ip,
    SecondFactor,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Account => "account",
            Reason::Ip => "ip",
            Reason::SecondFactor => "second_factor",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Blocked {
    pub retry_after: Duration,
    pub reason: Reason,
    pub first_refusal: bool,
}

impl Blocked {
    pub fn retry_after_secs(&self) -> u64 {
        let d = self.retry_after;
        (d.as_secs() + u64::from(d.subsec_nanos() > 0)).max(1)
    }
}

#[derive(Default)]
struct Entry {
    failures: u32,
    last_failure: Option<Instant>,
    blocked_until: Option<Instant>,
    refused: bool,
}

impl Entry {
    fn blocked_for(&self, now: Instant) -> Option<Duration> {
        self.blocked_until
            .map(|until| until.saturating_duration_since(now))
            .filter(|d| !d.is_zero())
    }

    fn refuse(&mut self, now: Instant, reason: Reason) -> Option<Blocked> {
        let retry_after = self.blocked_for(now)?;
        let first_refusal = !self.refused;
        self.refused = true;
        Some(Blocked {
            retry_after,
            reason,
            first_refusal,
        })
    }

    fn fail(&mut self, now: Instant, policy: &Policy) {
        if self
            .last_failure
            .is_some_and(|t| now.saturating_duration_since(t) > policy.window)
        {
            self.failures = 0;
        }
        self.failures += 1;
        self.last_failure = Some(now);
        if let Some(wait) = policy.wait_after(self.failures) {
            self.blocked_until = Some(now + wait);
            self.refused = false;
        }
    }

    fn stale(&self, now: Instant, window: Duration) -> bool {
        self.blocked_for(now).is_none()
            && self
                .last_failure
                .is_none_or(|t| now.saturating_duration_since(t) > window)
    }
}

struct Limiter {
    policy: &'static Policy,
    keys: Mutex<HashMap<String, Entry>>,
}

impl Limiter {
    fn new(policy: &'static Policy) -> Self {
        Limiter {
            policy,
            keys: Mutex::new(HashMap::new()),
        }
    }

    fn clear(&self, key: &str) {
        lock(&self.keys).remove(key);
    }

    fn refund(&self, key: &str) {
        if let Some(entry) = lock(&self.keys).get_mut(key) {
            entry.failures = entry.failures.saturating_sub(1);
            if entry.failures < self.policy.free_failures {
                entry.blocked_until = None;
            }
        }
    }
}

fn try_all(slots: &[(&Limiter, &str)], now: Instant) -> Result<(), Blocked> {
    let mut guards: Vec<_> = slots.iter().map(|(l, _)| lock(&l.keys)).collect();
    for ((limiter, key), map) in slots.iter().zip(guards.iter_mut()) {
        if let Some(b) = map
            .get_mut(*key)
            .and_then(|e| e.refuse(now, limiter.policy.reason))
        {
            return Err(b);
        }
    }
    for ((limiter, key), map) in slots.iter().zip(guards.iter_mut()) {
        if map.len() > PRUNE_ABOVE {
            map.retain(|_, e| !e.stale(now, limiter.policy.window));
        }
        map.entry(key.to_string())
            .or_default()
            .fail(now, limiter.policy);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub enum Account<'a> {
    User(Uuid),
    Email(&'a str),
}

impl Account<'_> {
    fn key(self) -> String {
        match self {
            Account::User(id) => format!("user:{id}"),
            Account::Email(email) => format!("email:{}", email.trim().to_lowercase()),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct Throttles {
    passwords: Limiter,
    ips: Limiter,
    second_factor: Limiter,
}

impl Default for Throttles {
    fn default() -> Self {
        Throttles {
            passwords: Limiter::new(&PASSWORD),
            ips: Limiter::new(&IP),
            second_factor: Limiter::new(&SECOND_FACTOR),
        }
    }
}

#[must_use = "dropping an attempt leaves it counted as a failure"]
pub struct Attempt<'a> {
    clear: Vec<(&'a Limiter, String)>,
    refund_ip: Option<(&'a Limiter, String)>,
}

impl Attempt<'_> {
    pub fn succeeded(self) {
        for (limiter, key) in &self.clear {
            limiter.clear(key);
        }
        if let Some((limiter, ip)) = &self.refund_ip {
            limiter.refund(ip);
        }
    }
}

impl Throttles {
    pub fn password(
        &self,
        account: Account<'_>,
        ip: &str,
        now: Instant,
    ) -> Result<Attempt<'_>, Blocked> {
        let key = account.key();
        attempt(
            &[(&self.passwords, &key), (&self.ips, ip)],
            now,
            account,
            Some(ip),
        )?;
        Ok(Attempt {
            clear: vec![(&self.passwords, key)],
            refund_ip: Some((&self.ips, ip.to_string())),
        })
    }

    pub fn login_code(&self, user: Uuid, ip: &str, now: Instant) -> Result<Attempt<'_>, Blocked> {
        let account = Account::User(user);
        let key = account.key();
        attempt(
            &[(&self.second_factor, &key), (&self.ips, ip)],
            now,
            account,
            Some(ip),
        )?;
        Ok(Attempt {
            clear: vec![(&self.second_factor, key.clone()), (&self.passwords, key)],
            refund_ip: Some((&self.ips, ip.to_string())),
        })
    }

    pub fn setup_code(&self, user: Uuid, now: Instant) -> Result<Attempt<'_>, Blocked> {
        let account = Account::User(user);
        let key = account.key();
        attempt(&[(&self.second_factor, &key)], now, account, None)?;
        Ok(Attempt {
            clear: vec![(&self.second_factor, key)],
            refund_ip: None,
        })
    }

    pub fn setup(&self, ip: &str, now: Instant) -> Result<Attempt<'_>, Blocked> {
        try_all(&[(&self.ips, ip)], now).inspect_err(|b| log_refusal(b, None, Some(ip)))?;
        Ok(Attempt {
            clear: Vec::new(),
            refund_ip: Some((&self.ips, ip.to_string())),
        })
    }

    pub fn passkey_options(&self, ip: &str, now: Instant) -> Result<(), Blocked> {
        try_all(&[(&self.ips, ip)], now).inspect_err(|b| log_refusal(b, None, Some(ip)))
    }

    pub fn passkey_signed_in(&self, ip: &str) {
        self.ips.refund(ip);
    }
}

fn attempt(
    slots: &[(&Limiter, &str)],
    now: Instant,
    account: Account<'_>,
    ip: Option<&str>,
) -> Result<(), Blocked> {
    try_all(slots, now).inspect_err(|b| log_refusal(b, Some(account), ip))
}

fn log_refusal(blocked: &Blocked, account: Option<Account<'_>>, ip: Option<&str>) {
    if !blocked.first_refusal {
        return;
    }
    let (user_id, email) = match account {
        Some(Account::User(id)) => (Some(id), None),
        Some(Account::Email(email)) => (None, Some(email)),
        None => (None, None),
    };
    tracing::warn!(
        user_id = user_id.map(tracing::field::display),
        email,
        ip,
        reason = blocked.reason.as_str(),
        "login throttled"
    );
}
