use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct CanonicalAccount {
    pub external_id: String,
    pub name: String,
    pub type_key: String,
    pub currency: String,
    pub meta: Value,
    pub health: Option<SyncHealth>,
    pub balance_as_of: Option<NaiveDate>,
}

#[derive(Debug, Clone)]
pub struct InstrumentRef {
    pub kind: String,
    pub symbol: Option<String>,
    pub isin: Option<String>,
    pub name: String,
    pub currency: String,
}

#[derive(Debug, Clone)]
pub struct CanonicalHolding {
    pub account_external_id: String,
    pub instrument: InstrumentRef,
    pub quantity: Decimal,
    pub cost_basis: Decimal,
    pub valuation: Option<Decimal>,
}

#[derive(Debug, Clone)]
pub struct CanonicalTransaction {
    pub account_external_id: String,
    pub external_id: String,
    pub kind: String,
    pub spent_on: NaiveDate,
    pub amount: Decimal,
    pub description: Option<String>,
    pub provider_meta: serde_json::Value,
    pub booked_on: Option<NaiveDate>,
}

#[derive(Debug, Clone)]
pub struct PricePoint {
    pub ts: DateTime<Utc>,
    pub unit_price: Decimal,
    pub currency: String,
}

#[derive(Debug, Clone, Default)]
pub struct Institution {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SkippedCounts {
    pub accounts: usize,
    pub holdings: usize,
    pub transactions: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncHealth {
    pub verified: bool,
    pub last_updated_on: Option<chrono::NaiveDate>,
    pub state: Option<String>,
    pub error_message: Option<String>,
    pub next_retry_on: Option<chrono::NaiveDate>,
}

impl SyncHealth {
    pub fn into_meta(health: Option<&SyncHealth>, mut meta: Value) -> Value {
        if !meta.is_object() {
            meta = Value::Object(Default::default());
        }
        meta["sync_health"] = serde_json::to_value(health).unwrap_or(Value::Null);
        meta
    }

    pub fn from_meta(meta: &Value) -> Option<SyncHealth> {
        let stored = meta.get("sync_health").filter(|v| !v.is_null())?;
        match serde_json::from_value(stored.clone()) {
            Ok(h) => Some(h),
            Err(e) => {
                tracing::warn!(error = %e, "stored sync health unreadable");
                None
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SyncResult {
    pub health: Option<SyncHealth>,
    pub institution: Institution,
    pub accounts: Vec<CanonicalAccount>,
    pub holdings: Vec<CanonicalHolding>,
    pub transactions: Vec<CanonicalTransaction>,
    pub skipped: SkippedCounts,
}

crate::text_enum::text_enum! {
    pub enum Sector {
        CommunicationServices = "communication_services",
        ConsumerDiscretionary = "consumer_discretionary",
        ConsumerStaples = "consumer_staples",
        Energy = "energy",
        Financials = "financials",
        HealthCare = "health_care",
        Industrials = "industrials",
        InformationTechnology = "information_technology",
        Materials = "materials",
        RealEstate = "real_estate",
        Utilities = "utilities",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, ts_rs::TS)]
pub struct CountryWeight {
    pub country: String,
    pub weight: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, ts_rs::TS)]
pub struct SectorWeight {
    pub sector: Sector,
    pub weight: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default, ts_rs::TS)]
pub struct Composition {
    pub countries: Vec<CountryWeight>,
    pub sectors: Vec<SectorWeight>,
}

impl Composition {
    pub fn merged(
        countries: impl IntoIterator<Item = (String, f64)>,
        sectors: impl IntoIterator<Item = (Sector, f64)>,
    ) -> Self {
        Composition {
            countries: sum_by_key(countries)
                .into_iter()
                .map(|(country, weight)| CountryWeight { country, weight })
                .collect(),
            sectors: sum_by_key(sectors)
                .into_iter()
                .map(|(sector, weight)| SectorWeight { sector, weight })
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.countries.is_empty() && self.sectors.is_empty()
    }
}

fn sum_by_key<K: PartialEq>(items: impl IntoIterator<Item = (K, f64)>) -> Vec<(K, f64)> {
    let mut out: Vec<(K, f64)> = Vec::new();
    for (key, weight) in items {
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, w)) => *w += weight,
            None => out.push((key, weight)),
        }
    }
    out
}
