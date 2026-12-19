use chrono::{DateTime, Utc};
use gripsou_core::dto::PricePoint;
use rust_decimal::Decimal;

pub(crate) fn map_points(rows: &[(i64, f64)], currency: &str) -> Vec<PricePoint> {
    let mut out: Vec<PricePoint> = Vec::with_capacity(rows.len());
    for &(ts, close) in rows {
        let Some(unit_price) = Decimal::from_f64_retain(close).map(|d| d.round_dp(6)) else {
            continue;
        };
        let Some(ts) = DateTime::from_timestamp(ts, 0).map(day_start) else {
            continue;
        };
        if out.last().map(|p: &PricePoint| p.ts) == Some(ts) {
            out.pop();
        }
        out.push(PricePoint {
            ts,
            unit_price,
            currency: currency.to_string(),
        });
    }
    out
}

fn day_start(ts: DateTime<Utc>) -> DateTime<Utc> {
    ts.date_naive().and_hms_opt(0, 0, 0).unwrap().and_utc()
}
