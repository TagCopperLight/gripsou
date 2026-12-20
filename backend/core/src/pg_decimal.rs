use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use rust_decimal::Decimal;
use sqlx::decode::Decode;
use sqlx::error::BoxDynError;
use sqlx::postgres::{PgTypeInfo, PgValueFormat, PgValueRef, Postgres};
use sqlx::types::Type;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct PgDecimal(pub Decimal);

impl From<PgDecimal> for Decimal {
    fn from(v: PgDecimal) -> Self {
        v.0
    }
}

impl From<Decimal> for PgDecimal {
    fn from(v: Decimal) -> Self {
        Self(v)
    }
}

impl Type<Postgres> for PgDecimal {
    fn type_info() -> PgTypeInfo {
        <Decimal as Type<Postgres>>::type_info()
    }

    fn compatible(ty: &PgTypeInfo) -> bool {
        <Decimal as Type<Postgres>>::compatible(ty)
    }
}

const POW10: [u128; 29] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
    1_000_000_000,
    10_000_000_000,
    100_000_000_000,
    1_000_000_000_000,
    10_000_000_000_000,
    100_000_000_000_000,
    1_000_000_000_000_000,
    10_000_000_000_000_000,
    100_000_000_000_000_000,
    1_000_000_000_000_000_000,
    10_000_000_000_000_000_000,
    100_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000_000,
];

const MAX_U96: u128 = (1u128 << 96) - 1;

fn decode_binary_fast(buf: &[u8]) -> Option<Decimal> {
    if buf.len() < 8 {
        return None;
    }
    let ndigits = u16::from_be_bytes([buf[0], buf[1]]) as usize;
    let weight = i16::from_be_bytes([buf[2], buf[3]]) as i32;
    let sign = u16::from_be_bytes([buf[4], buf[5]]);
    let dscale = u16::from_be_bytes([buf[6], buf[7]]) as i32;

    if (sign != 0x0000 && sign != 0x4000) || dscale > 28 || buf.len() != 8 + ndigits * 2 {
        return None;
    }
    let negative = sign == 0x4000;
    if ndigits == 0 {
        return Some(Decimal::from_parts(0, 0, 0, false, dscale as u32));
    }
    if ndigits > 7 {
        return None;
    }

    let mut mantissa: u128 = 0;
    for i in 0..ndigits {
        let off = 8 + i * 2;
        let digit = u16::from_be_bytes([buf[off], buf[off + 1]]);
        if digit >= 10_000 {
            return None;
        }
        mantissa = mantissa * 10_000 + digit as u128;
    }

    let raw_scale = 4 * ((ndigits as i32) - 1 - weight);
    let diff = dscale - raw_scale;
    let final_mantissa = if diff > 0 {
        let shift = diff as usize;
        if shift >= POW10.len() {
            return None;
        }
        mantissa.checked_mul(POW10[shift])?
    } else if diff < 0 {
        let shift = (-diff) as usize;
        if shift >= POW10.len() {
            return None;
        }
        let divisor = POW10[shift];
        if !mantissa.is_multiple_of(divisor) {
            return None;
        }
        mantissa / divisor
    } else {
        mantissa
    };

    if final_mantissa > MAX_U96 {
        return None;
    }
    let lo = final_mantissa as u32;
    let mid = (final_mantissa >> 32) as u32;
    let hi = (final_mantissa >> 64) as u32;
    Some(Decimal::from_parts(lo, mid, hi, negative, dscale as u32))
}

impl<'r> Decode<'r, Postgres> for PgDecimal {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        if value.format() == PgValueFormat::Binary
            && let Ok(bytes) = value.as_bytes()
            && let Some(dec) = decode_binary_fast(bytes)
        {
            return Ok(Self(dec));
        }
        Ok(Self(<Decimal as Decode<'r, Postgres>>::decode(value)?))
    }
}

#[derive(Debug, Clone, Default)]
pub struct PgDecimalVec(pub Vec<Decimal>);

impl Type<Postgres> for PgDecimalVec {
    fn type_info() -> PgTypeInfo {
        <Vec<Decimal> as Type<Postgres>>::type_info()
    }

    fn compatible(ty: &PgTypeInfo) -> bool {
        <Vec<Decimal> as Type<Postgres>>::compatible(ty)
    }
}

fn decode_decimal_array_fast(buf: &[u8]) -> Option<Vec<Decimal>> {
    if buf.len() < 12 {
        return None;
    }
    let ndim = i32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if ndim == 0 {
        return Some(Vec::new());
    }
    if ndim != 1 || buf.len() < 20 {
        return None;
    }
    let has_null = i32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if has_null != 0 {
        return None;
    }
    let len = i32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]);
    if len < 0 {
        return None;
    }
    let mut out = Vec::with_capacity(len as usize);
    let mut pos = 20usize;
    for _ in 0..len {
        if pos + 4 > buf.len() {
            return None;
        }
        let elen = i32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
        pos += 4;
        if elen < 0 || pos + (elen as usize) > buf.len() {
            return None;
        }
        let dec = decode_binary_fast(&buf[pos..pos + elen as usize])?;
        out.push(dec);
        pos += elen as usize;
    }
    Some(out)
}

impl<'r> Decode<'r, Postgres> for PgDecimalVec {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        if value.format() == PgValueFormat::Binary
            && let Ok(bytes) = value.as_bytes()
            && let Some(v) = decode_decimal_array_fast(bytes)
        {
            return Ok(Self(v));
        }
        Ok(Self(<Vec<Decimal> as Decode<'r, Postgres>>::decode(value)?))
    }
}

#[derive(Debug, Clone, Default)]
pub struct PgDateVec(pub Vec<NaiveDate>);

impl Type<Postgres> for PgDateVec {
    fn type_info() -> PgTypeInfo {
        <Vec<NaiveDate> as Type<Postgres>>::type_info()
    }

    fn compatible(ty: &PgTypeInfo) -> bool {
        <Vec<NaiveDate> as Type<Postgres>>::compatible(ty)
    }
}

fn decode_date_array_fast(buf: &[u8]) -> Option<Vec<NaiveDate>> {
    if buf.len() < 12 {
        return None;
    }
    let ndim = i32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if ndim == 0 {
        return Some(Vec::new());
    }
    if ndim != 1 || buf.len() < 20 {
        return None;
    }
    let has_null = i32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if has_null != 0 {
        return None;
    }
    let len = i32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]);
    if len < 0 {
        return None;
    }
    let epoch = NaiveDate::from_ymd_opt(2000, 1, 1)?;
    let mut out = Vec::with_capacity(len as usize);
    let mut pos = 20usize;
    for _ in 0..len {
        if pos + 8 > buf.len() {
            return None;
        }
        let elen = i32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
        pos += 4;
        if elen != 4 {
            return None;
        }
        let days = i32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
        pos += 4;
        out.push(epoch + Duration::days(days as i64));
    }
    Some(out)
}

impl<'r> Decode<'r, Postgres> for PgDateVec {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        if value.format() == PgValueFormat::Binary
            && let Ok(bytes) = value.as_bytes()
            && let Some(v) = decode_date_array_fast(bytes)
        {
            return Ok(Self(v));
        }
        Ok(Self(<Vec<NaiveDate> as Decode<'r, Postgres>>::decode(
            value,
        )?))
    }
}

#[derive(Debug, Clone, Default)]
pub struct PgTimestampVec(pub Vec<DateTime<Utc>>);

impl Type<Postgres> for PgTimestampVec {
    fn type_info() -> PgTypeInfo {
        <Vec<DateTime<Utc>> as Type<Postgres>>::type_info()
    }

    fn compatible(ty: &PgTypeInfo) -> bool {
        <Vec<DateTime<Utc>> as Type<Postgres>>::compatible(ty)
    }
}

fn decode_timestamp_array_fast(buf: &[u8]) -> Option<Vec<DateTime<Utc>>> {
    if buf.len() < 12 {
        return None;
    }
    let ndim = i32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if ndim == 0 {
        return Some(Vec::new());
    }
    if ndim != 1 || buf.len() < 20 {
        return None;
    }
    let has_null = i32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if has_null != 0 {
        return None;
    }
    let len = i32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]);
    if len < 0 {
        return None;
    }
    let epoch = Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).single()?;
    let mut out = Vec::with_capacity(len as usize);
    let mut pos = 20usize;
    for _ in 0..len {
        if pos + 12 > buf.len() {
            return None;
        }
        let elen = i32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
        pos += 4;
        if elen != 8 {
            return None;
        }
        let micros = i64::from_be_bytes([
            buf[pos],
            buf[pos + 1],
            buf[pos + 2],
            buf[pos + 3],
            buf[pos + 4],
            buf[pos + 5],
            buf[pos + 6],
            buf[pos + 7],
        ]);
        pos += 8;
        out.push(epoch + Duration::microseconds(micros));
    }
    Some(out)
}

impl<'r> Decode<'r, Postgres> for PgTimestampVec {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        if value.format() == PgValueFormat::Binary
            && let Ok(bytes) = value.as_bytes()
            && let Some(v) = decode_timestamp_array_fast(bytes)
        {
            return Ok(Self(v));
        }
        Ok(Self(<Vec<DateTime<Utc>> as Decode<'r, Postgres>>::decode(
            value,
        )?))
    }
}

#[derive(Debug, Clone, Default)]
pub struct PgCurrencyVec {
    pub dict: Vec<String>,
    pub ids: Vec<u16>,
}

impl Type<Postgres> for PgCurrencyVec {
    fn type_info() -> PgTypeInfo {
        <Vec<String> as Type<Postgres>>::type_info()
    }

    fn compatible(ty: &PgTypeInfo) -> bool {
        <Vec<String> as Type<Postgres>>::compatible(ty)
    }
}

fn decode_currency_array_fast(buf: &[u8]) -> Option<PgCurrencyVec> {
    if buf.len() < 12 {
        return None;
    }
    let ndim = i32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if ndim == 0 {
        return Some(PgCurrencyVec::default());
    }
    if ndim != 1 || buf.len() < 20 {
        return None;
    }
    let has_null = i32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if has_null != 0 {
        return None;
    }
    let len = i32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]);
    if len < 0 {
        return None;
    }
    let mut dict: Vec<String> = Vec::with_capacity(2);
    let mut ids: Vec<u16> = Vec::with_capacity(len as usize);
    let mut last_idx: Option<u16> = None;
    let mut pos = 20usize;
    for _ in 0..len {
        if pos + 4 > buf.len() {
            return None;
        }
        let elen = i32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
        pos += 4;
        if elen < 0 || pos + (elen as usize) > buf.len() {
            return None;
        }
        let s = std::str::from_utf8(&buf[pos..pos + elen as usize]).ok()?;
        pos += elen as usize;
        if let Some(li) = last_idx
            && dict[li as usize] == s
        {
            ids.push(li);
            continue;
        }
        let idx = if let Some(found) = dict.iter().position(|d| d == s) {
            found as u16
        } else {
            let idx = u16::try_from(dict.len()).ok()?;
            dict.push(s.to_owned());
            idx
        };
        last_idx = Some(idx);
        ids.push(idx);
    }
    Some(PgCurrencyVec { dict, ids })
}

impl<'r> Decode<'r, Postgres> for PgCurrencyVec {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        if value.format() == PgValueFormat::Binary
            && let Ok(bytes) = value.as_bytes()
            && let Some(v) = decode_currency_array_fast(bytes)
        {
            return Ok(v);
        }
        let strings = <Vec<String> as Decode<'r, Postgres>>::decode(value)?;
        let mut dict: Vec<String> = Vec::with_capacity(2);
        let mut ids: Vec<u16> = Vec::with_capacity(strings.len());
        for s in strings {
            let idx = if let Some(found) = dict.iter().position(|d| *d == s) {
                found as u16
            } else {
                let idx = dict.len() as u16;
                dict.push(s);
                idx
            };
            ids.push(idx);
        }
        Ok(Self { dict, ids })
    }
}
