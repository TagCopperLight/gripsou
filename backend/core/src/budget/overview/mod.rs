pub mod calc;

use uuid::Uuid;

use crate::error::CoreError;
use crate::repo::budget::{
    category,
    summary::{month_category_totals, range_category_totals},
};
use calc::{Month, Period, Summary, Trend};

pub async fn summary(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    period: Period,
) -> Result<Summary, CoreError> {
    let (from, to) = period.window();
    let rows = match period {
        Period::Month(_) => month_category_totals(pool, user_id, from, to).await?,
        Period::Range { .. } => range_category_totals(pool, user_id, from, to).await?,
    };
    Ok(calc::summarise(&rows, period))
}

pub async fn trend_for(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    anchor: Month,
    months: u32,
) -> Result<Trend, CoreError> {
    let from = anchor.minus(months - 1).bounds().0;
    let to = anchor.bounds().1;
    let (rows, fold) = tokio::try_join!(
        month_category_totals(pool, user_id, from, to),
        category::catch_all_expense(pool, user_id),
    )?;
    Ok(calc::trend(&rows, anchor, months, fold))
}
