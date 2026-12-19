use std::collections::{HashMap, HashSet};

use gripsou_core::dto::{
    CanonicalAccount, CanonicalHolding, CanonicalTransaction, Institution, InstrumentRef,
    SyncResult,
};
use rust_decimal::Decimal;
use serde_json::json;

use crate::powens::model::{BankAccount, Connection, Investment, PowensTransaction};

pub fn map_type_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "checking" | "joint" | "deposit" => "checking",
        "savings" | "livret_a" | "livret_b" | "ldds" | "cel" | "csl" | "cat" | "pel" => "savings",
        "pea" => "pea",
        "lifeinsurance" => "life_insurance",
        "per" | "perp" | "pee" | "perco" | "madelin" | "article83" | "rsp" => "retirement",
        "loan" | "card" => return None,
        _ => "brokerage",
    })
}

pub fn is_invest_type(name: &str) -> bool {
    !matches!(map_type_key(name), Some("checking" | "savings") | None)
}

pub fn is_liquidity(inv: &Investment) -> bool {
    inv.code.as_deref() == Some("XX-liquidity")
        || inv.stock_symbol.as_deref() == Some("XX-liquidity")
}

fn map_institution(connections: &[Connection]) -> Institution {
    connections
        .iter()
        .find_map(|c| c.connector.as_ref())
        .map(|c| Institution {
            key: c.uuid.clone().unwrap_or_default(),
            name: c.name.clone().unwrap_or_default(),
        })
        .unwrap_or_default()
}

fn day(value: Option<&str>) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(value?.get(..10)?, "%Y-%m-%d").ok()
}

pub fn map_account(acct: &BankAccount, type_key: &str) -> CanonicalAccount {
    let type_name = acct.r#type.as_deref().unwrap_or("unknown");
    let is_invest = is_invest_type(type_name);

    let currency = acct
        .currency
        .as_ref()
        .map(|c| c.id.clone())
        .unwrap_or_default();
    let name = acct
        .original_name
        .clone()
        .or_else(|| acct.name.clone())
        .unwrap_or_else(|| format!("Account {}", acct.id));

    CanonicalAccount {
        external_id: acct.id.to_string(),
        name,
        type_key: type_key.to_string(),
        currency,
        meta: json!({
            "powens_type": type_name,
            "is_invest": is_invest,
            "iban": acct.iban,
            "number": acct.number,
            "id_connection": acct.id_connection,
        }),
        balance_as_of: day(acct.last_update.as_deref()),
        health: None,
    }
}

fn instrument_currency(inv: &Investment, account_currency: &str) -> String {
    inv.original_currency
        .as_ref()
        .map(|c| c.id.clone())
        .unwrap_or_else(|| account_currency.to_string())
}

pub fn map_investment(inv: &Investment, account_currency: &str) -> Option<CanonicalHolding> {
    if inv.deleted.is_some() {
        return None;
    }

    if is_liquidity(inv) {
        return None;
    }

    let (isin, symbol) = match (inv.code_type.as_deref(), inv.code.as_deref()) {
        (Some("ISIN"), Some(code)) => (Some(code.to_string()), None),
        _ => (None, inv.stock_symbol.clone().or_else(|| inv.code.clone())),
    };
    if isin.is_none() && symbol.is_none() {
        return None;
    }

    let quantity = inv.quantity.unwrap_or(Decimal::ZERO);
    let unitprice = inv.unitprice.unwrap_or(Decimal::ZERO);

    Some(CanonicalHolding {
        account_external_id: inv.id_account.to_string(),
        instrument: InstrumentRef {
            kind: "equity".to_string(),
            symbol,
            isin,
            name: inv
                .label
                .clone()
                .unwrap_or_else(|| format!("Investment {}", inv.id)),
            currency: instrument_currency(inv, account_currency),
        },
        quantity,
        cost_basis: quantity * unitprice,
        valuation: inv.valuation,
    })
}

fn cash_holding(
    acct: &BankAccount,
    invested: Decimal,
    liquidity: Option<Decimal>,
) -> Option<CanonicalHolding> {
    let balance = acct.balance.unwrap_or(Decimal::ZERO);
    let type_name = acct.r#type.as_deref().unwrap_or("unknown");
    let is_invest = is_invest_type(type_name);

    let quantity = if is_invest {
        let cash = liquidity.unwrap_or(balance - invested);
        if cash <= Decimal::ZERO {
            return None;
        }
        cash
    } else {
        balance
    };

    let currency = acct
        .currency
        .as_ref()
        .map(|c| c.id.clone())
        .unwrap_or_default();
    let cash_name = acct
        .currency
        .as_ref()
        .and_then(|c| c.name.clone())
        .unwrap_or_else(|| currency.clone());

    Some(CanonicalHolding {
        account_external_id: acct.id.to_string(),
        instrument: InstrumentRef {
            kind: "cash".to_string(),
            symbol: None,
            isin: None,
            name: cash_name,
            currency,
        },
        quantity,
        cost_basis: quantity,
        valuation: Some(quantity),
    })
}

pub fn map_sync(
    accounts: &[BankAccount],
    investments: &[Investment],
    transactions: &[PowensTransaction],
    connections: &[Connection],
) -> SyncResult {
    let mut result = SyncResult {
        institution: map_institution(connections),
        ..Default::default()
    };
    let mut by_account: HashMap<i64, Vec<&Investment>> = HashMap::new();
    for inv in investments {
        if inv.deleted.is_none() {
            by_account.entry(inv.id_account).or_default().push(inv);
        } else {
            result.skipped.holdings += 1;
        }
    }

    for acct in accounts {
        if acct.deleted.is_some() {
            result.skipped.accounts += 1;
            continue;
        }
        let powens_type = acct.r#type.as_deref().unwrap_or("unknown");
        let Some(type_key) = map_type_key(powens_type) else {
            tracing::debug!(powens_type, "account skipped: no asset type");
            result.skipped.accounts += 1;
            continue;
        };
        result.accounts.push(map_account(acct, type_key));

        let account_currency = acct.currency.as_ref().map(|c| c.id.as_str()).unwrap_or("");

        let mut invested = Decimal::ZERO;
        let mut liquidity: Option<Decimal> = None;
        if let Some(invs) = by_account.get(&acct.id) {
            for inv in invs {
                if is_liquidity(inv) {
                    *liquidity.get_or_insert(Decimal::ZERO) +=
                        inv.valuation.unwrap_or(Decimal::ZERO);
                    continue;
                }
                if let Some(holding) = map_investment(inv, account_currency) {
                    invested += holding.valuation.unwrap_or(Decimal::ZERO);
                    result.holdings.push(holding);
                } else {
                    result.skipped.holdings += 1;
                }
            }
        }

        if let Some(cash) = cash_holding(acct, invested, liquidity) {
            result.holdings.push(cash);
        }
    }

    let emitted: HashSet<&str> = result
        .accounts
        .iter()
        .map(|a| a.external_id.as_str())
        .collect();
    result.transactions = map_transactions(transactions)
        .into_iter()
        .filter(|t| emitted.contains(t.account_external_id.as_str()))
        .collect();
    result.skipped.transactions = transactions.len().saturating_sub(result.transactions.len());

    apply_health(&mut result, accounts, connections);
    result
}

pub fn strip_card_mask(wording: &str) -> &str {
    let Some(idx) = wording.rfind("CB*") else {
        return wording;
    };
    let tail = &wording[idx + 3..];
    if tail.is_empty() || !tail.chars().all(|c| c.is_ascii_digit()) {
        return wording;
    }
    wording[..idx].trim_end()
}

pub fn map_txn_type(powens_type: Option<&str>, value: Decimal) -> &'static str {
    let negative = value < Decimal::ZERO;
    match powens_type.unwrap_or("") {
        "transfer" | "order" => "transfer",
        "profit" => "dividend",
        "market_fee" => {
            if negative {
                "fee"
            } else {
                "interest"
            }
        }
        "bank" | "fee" => "fee",
        "market_order" => {
            if negative {
                "buy"
            } else {
                "sell"
            }
        }
        _ if negative => "withdrawal",
        _ => "deposit",
    }
}

pub fn map_transaction(t: &PowensTransaction) -> Option<CanonicalTransaction> {
    if t.coming || t.deleted.is_some() {
        return None;
    }
    let value = t.value?;
    let spent_on = t.rdate.or(t.date)?;
    let booked_on = t.date.or(t.rdate);
    Some(CanonicalTransaction {
        account_external_id: t.id_account.to_string(),
        external_id: t.id.to_string(),
        kind: map_txn_type(t.r#type.as_deref(), value).to_string(),
        spent_on,
        amount: value,
        description: t.wording.as_deref().map(|w| strip_card_mask(w).to_string()),
        provider_meta: serde_json::Value::Object(t.raw.clone()),
        booked_on,
    })
}

pub fn map_transactions(txns: &[PowensTransaction]) -> Vec<CanonicalTransaction> {
    txns.iter().filter_map(map_transaction).collect()
}

fn apply_health(result: &mut SyncResult, accounts: &[BankAccount], connections: &[Connection]) {
    fn health(
        raw: Option<&crate::powens::model::SourceHealth>,
        date: Option<&str>,
    ) -> gripsou_core::dto::SyncHealth {
        gripsou_core::dto::SyncHealth {
            verified: raw.is_some(),
            last_updated_on: day(date),
            state: raw.and_then(|h| h.state.clone()),
            error_message: raw.and_then(|h| h.error_message.clone()),
            next_retry_on: day(raw.and_then(|h| h.next_try.as_deref())),
        }
    }
    for mapped in &mut result.accounts {
        let Some(account) = accounts
            .iter()
            .find(|a| a.id.to_string() == mapped.external_id)
        else {
            continue;
        };
        let connection = connections
            .iter()
            .find(|c| Some(c.id) == account.id_connection);
        let source = connection.and_then(|c| {
            c.sources
                .iter()
                .find(|s| Some(s.id) == account.id_source && s.disabled.is_none())
        });
        let raw = source
            .map(|s| &s.health)
            .or_else(|| connection.map(|c| &c.health));
        let mut observed = health(raw, account.last_update.as_deref());
        if let Some(error) = account.error.as_ref().filter(|s| !s.is_empty()) {
            observed.error_message = Some(error.clone());
        }
        if observed.state.is_none()
            && observed.error_message.is_none()
            && let Some(c) = connection
        {
            observed.state = c.health.state.clone();
            observed.error_message = c.health.error_message.clone();
            observed.next_retry_on = observed
                .next_retry_on
                .or_else(|| day(c.health.next_try.as_deref()));
        }
        mapped.health = Some(observed);
        mapped.meta["id_source"] = json!(account.id_source);
    }
    let observed = if connections.len() == 1 {
        let c = &connections[0];
        let raw = if c.health.state.is_some() || c.health.error_message.is_some() {
            &c.health
        } else {
            c.sources
                .iter()
                .find(|s| {
                    s.disabled.is_none()
                        && (s.health.state.is_some() || s.health.error_message.is_some())
                })
                .map(|s| &s.health)
                .unwrap_or(&c.health)
        };
        Some(health(Some(raw), c.health.last_update.as_deref()))
    } else if connections.is_empty() {
        Some(health(None, None))
    } else {
        None
    };
    result.health = observed;
}
