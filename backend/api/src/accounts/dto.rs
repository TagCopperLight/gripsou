use gripsou_providers::registry::Logos;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::connections::dto::provider_name;
use crate::wire::{day_to_millis, ratio};

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct NetWorthPoint {
    pub t: i64,
    pub net_worth: Option<String>,
    pub invested: Option<String>,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct NetWorthSummary {
    pub net_worth: String,
    pub invested: String,
    pub gain_abs: String,
    pub gain_pct: String,
    pub fx_missing: bool,
}

#[derive(Serialize, TS)]
pub struct NetWorthResponse {
    pub points: Vec<NetWorthPoint>,
    pub summary: NetWorthSummary,
}

impl NetWorthResponse {
    pub fn from_rows(rows: &[gripsou_core::repo::valuation::NetWorthRow]) -> Self {
        let points: Vec<NetWorthPoint> = rows
            .iter()
            .map(|r| NetWorthPoint {
                t: day_to_millis(r.as_of),
                net_worth: r.net_worth.map(|v| v.to_string()),
                invested: r.invested.map(|v| v.to_string()),
            })
            .collect();

        let mut valued = rows.iter().filter_map(|r| r.net_worth);
        let first = valued.next().unwrap_or(Decimal::ZERO);
        let gain_abs = valued.next_back().unwrap_or(first) - first;
        let gain_pct = ratio(gain_abs, first);
        let last = rows.last();
        let net_worth = last.and_then(|r| r.net_worth).unwrap_or(Decimal::ZERO);
        let invested = last.and_then(|r| r.invested).unwrap_or(Decimal::ZERO);
        let fx_missing = last.is_some_and(|r| r.fx_missing);

        NetWorthResponse {
            points,
            summary: NetWorthSummary {
                net_worth: net_worth.to_string(),
                invested: invested.to_string(),
                gain_abs: gain_abs.to_string(),
                gain_pct: gain_pct.to_string(),
                fx_missing,
            },
        }
    }
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub connection_id: String,
    pub name: String,
    pub color: String,
    pub type_key: String,
    pub value: String,
    pub currency: String,
    pub value_native: Option<String>,
    pub fx_missing: bool,
    pub last_sync_at: Option<i64>,
    pub source_name: String,
    pub source_logo: Option<String>,
}

impl Account {
    pub fn from_row(r: gripsou_core::repo::valuation::AccountRow, logos: &Logos) -> Self {
        let source_name = source_name(&r);
        Account {
            id: r.account_id.to_string(),
            connection_id: r.connection_id.to_string(),
            name: r.name,
            color: r.color,
            type_key: r.type_key,
            value: r.value.to_string(),
            currency: r.currency,
            value_native: r.value_native.map(|v| v.to_string()),
            fx_missing: r.fx_missing,
            last_sync_at: r.last_sync_at.map(|d| d.timestamp_millis()),
            source_logo: logos.institution(&r.provider_key, r.institution_key.as_deref()),
            source_name,
        }
    }
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SeriesAccount {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Serialize, TS)]
pub struct SeriesPoint {
    pub t: i64,
    pub values: std::collections::HashMap<String, Option<String>>,
}

#[derive(Serialize, TS)]
#[ts(rename = "AccountSeries")]
pub struct AccountSeriesResponse {
    pub accounts: Vec<SeriesAccount>,
    pub points: Vec<SeriesPoint>,
}

impl AccountSeriesResponse {
    pub fn from_rows(rows: Vec<gripsou_core::repo::valuation::AccountSeriesRow>) -> Self {
        use std::collections::HashMap;
        let mut accounts: Vec<SeriesAccount> = Vec::new();
        let mut id_strings: HashMap<uuid::Uuid, String> = HashMap::new();
        let mut points: Vec<SeriesPoint> = Vec::new();
        let mut idx_by_t: HashMap<i64, usize> = HashMap::new();
        let mut latest_value: HashMap<uuid::Uuid, Option<Decimal>> = HashMap::new();

        for r in rows {
            let id_str = id_strings
                .entry(r.account_id)
                .or_insert_with(|| {
                    let s = r.account_id.to_string();
                    accounts.push(SeriesAccount {
                        id: s.clone(),
                        name: r.name.to_string(),
                        color: r.color.to_string(),
                    });
                    s
                })
                .clone();
            latest_value.insert(r.account_id, r.value);
            let t = day_to_millis(r.as_of);
            let pos = match idx_by_t.get(&t) {
                Some(&p) => p,
                None => {
                    idx_by_t.insert(t, points.len());
                    points.push(SeriesPoint {
                        t,
                        values: HashMap::with_capacity(accounts.len().max(4)),
                    });
                    points.len() - 1
                }
            };
            points[pos]
                .values
                .insert(id_str, r.value.map(|v| v.to_string()));
        }

        let latest_by_str: HashMap<&str, Option<Decimal>> = id_strings
            .iter()
            .map(|(uid, s)| (s.as_str(), latest_value.get(uid).copied().flatten()))
            .collect();

        accounts.sort_by(|a, b| {
            let av = latest_by_str
                .get(a.id.as_str())
                .copied()
                .flatten()
                .unwrap_or_default();
            let bv = latest_by_str
                .get(b.id.as_str())
                .copied()
                .flatten()
                .unwrap_or_default();
            bv.cmp(&av).then_with(|| a.id.cmp(&b.id))
        });

        AccountSeriesResponse { accounts, points }
    }
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountReq {
    pub name: String,
    pub type_key: String,
    pub color: String,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdatedAccount {
    pub id: String,
    pub name: String,
    pub color: String,
    pub type_key: String,
}

impl UpdatedAccount {
    pub fn from_row(r: gripsou_core::repo::account::UpdatedAccount) -> Self {
        UpdatedAccount {
            id: r.id.to_string(),
            name: r.name,
            color: r.color,
            type_key: r.type_key,
        }
    }
}

pub fn source_name_parts(institution_name: Option<&str>, provider_key: &str) -> String {
    institution_name
        .map(str::to_string)
        .unwrap_or_else(|| provider_name(provider_key).to_string())
}

pub fn source_name(r: &gripsou_core::repo::valuation::AccountRow) -> String {
    source_name_parts(r.institution_name.as_deref(), &r.provider_key)
}
