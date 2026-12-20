use rust_decimal::Decimal;
use uuid::Uuid;

use crate::budget::vocab::CategorySource;
use crate::error::CoreError;

#[derive(Debug, PartialEq, Eq)]
pub enum ReviewWrite {
    Done,
    NotFound,
    Refused,
    BadConfidence,
}

async fn not_written(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    txn_id: Uuid,
) -> Result<ReviewWrite, CoreError> {
    let owned = sqlx::query_scalar!(
        r#"
        select exists(select 1 from user_transactions($2) t where t.id = $1) as "e!"
        "#,
        txn_id,
        user_id
    )
    .fetch_one(pool)
    .await?;
    Ok(if owned {
        ReviewWrite::Refused
    } else {
        ReviewWrite::NotFound
    })
}

pub async fn accept(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    txn_id: Uuid,
) -> Result<ReviewWrite, CoreError> {
    let mut tx = crate::db::begin_user_writes(pool, user_id).await?;
    let n = sqlx::query!(
        r#"
        update transaction t set category_reviewed_at = now()
         where t.id = $1
           and t.id in (select id from user_transactions($2))
           and t.category_source = $3
           and t.budget_category_id is not null
           and t.category_reviewed_at is null
        "#,
        txn_id,
        user_id,
        CategorySource::Ai as CategorySource,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    if n == 1 {
        Ok(ReviewWrite::Done)
    } else {
        not_written(pool, user_id, txn_id).await
    }
}

pub async fn undo(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    txn_id: Uuid,
    category_id: Option<Uuid>,
    confidence: Option<Decimal>,
) -> Result<ReviewWrite, CoreError> {
    if confidence.is_some_and(|c| c < Decimal::ZERO || c > Decimal::ONE) {
        return Ok(ReviewWrite::BadConfidence);
    }
    let mut tx = crate::db::begin_user_writes(pool, user_id).await?;
    let n = sqlx::query!(
        r#"
        update transaction t
           set budget_category_id = $3,
               category_source = $5,
               category_confidence = $4,
               category_reviewed_at = null
         where t.id = $1
           and t.id in (select id from user_transactions($2))
           and t.category_reviewed_at is not null
           and t.category_source in ($5, $6)
           and t.transfer_pair_id is null
           and ($3::uuid is null
                or exists (select 1 from budget_category c
                            where c.id = $3 and c.user_id = $2))
        "#,
        txn_id,
        user_id,
        category_id,
        confidence,
        CategorySource::Ai as CategorySource,
        CategorySource::User as CategorySource,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    if n == 1 {
        Ok(ReviewWrite::Done)
    } else {
        not_written(pool, user_id, txn_id).await
    }
}

pub async fn review_count(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    threshold: Decimal,
) -> Result<i64, CoreError> {
    Ok(sqlx::query_scalar!(
        r#"
        select count(*) as "n!"
        from transaction t
        join account a    on a.id = t.account_id
        join connection c on c.id = a.connection_id
        left join budget_category bc on bc.id = t.budget_category_id
        where c.user_id = $1
          and not budget_investment_leg(t.type)
          and t.category_source = 'ai'
          and t.category_reviewed_at is null
          and budget_needs_review(
              t.category_source, t.category_reviewed_at,
              t.category_confidence, bc.kind, $2
          )
        "#,
        user_id,
        threshold
    )
    .fetch_one(pool)
    .await?)
}
