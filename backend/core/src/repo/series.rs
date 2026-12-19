use chrono::{Duration, NaiveDate};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::CoreError;

pub const CHART_TARGET_POINTS: usize = 400;

pub fn sample_days(from: NaiveDate, to: NaiveDate, target: usize) -> Vec<NaiveDate> {
    let span = (to - from).num_days();
    if span <= 0 {
        return vec![to];
    }
    let points = (span + 1) as u64;
    let step = match target as u64 {
        0 => points,
        t => points.div_ceil(t).max(1),
    } as i64;

    let mut days = Vec::new();
    let mut d = to;
    while d >= from {
        days.push(d);
        d -= Duration::days(step);
    }
    days.reverse();
    if days.first() != Some(&from) {
        days.insert(0, from);
    }
    days
}

pub async fn history_start(pool: &PgPool, user_id: Uuid) -> Result<Option<NaiveDate>, CoreError> {
    let row = sqlx::query_scalar!(
        r#"
        select min(least(
            (select hs.as_of from holding_snapshot hs
              where hs.holding_id = h.id
              order by hs.as_of asc limit 1),
            (select hb.as_of from holding_backfill hb
              where hb.holding_id = h.id
              order by hb.as_of asc limit 1)
        )) as "min_as_of?"
        from holding h
        join account a    on a.id = h.account_id
        join connection c on c.id = a.connection_id
        where c.user_id = $1
        "#,
        user_id,
    )
    .fetch_one(pool)
    .await?;
    Ok(row)
}
