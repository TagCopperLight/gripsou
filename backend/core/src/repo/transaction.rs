//! Not append-only: Powens corrects rows after the fact, so the provider wins on the fields it
//! owns.

use uuid::Uuid;

use crate::dto::CanonicalTransaction;
use crate::error::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxnWrite {
    Inserted,
    Updated,
}

pub struct BatchTxnCounts {
    pub inserted: usize,
    pub updated: usize,
}

/// Batch upsert for provider syncs. Deduplicates by `(account_id, external_id)` keeping the last
/// occurrence and skips rewriting unchanged rows so dead tuples and GIN index churn stay minimal.
pub async fn upsert_transactions(
    conn: &mut sqlx::PgConnection,
    items: &[(Uuid, &CanonicalTransaction)],
) -> Result<BatchTxnCounts, CoreError> {
    if items.is_empty() {
        return Ok(BatchTxnCounts {
            inserted: 0,
            updated: 0,
        });
    }

    // Deduplicate on `(account_id, external_id)` keeping the latest row, matching sequential upserts.
    let mut last_idx: std::collections::HashMap<(Uuid, &str), usize> =
        std::collections::HashMap::with_capacity(items.len());
    for (i, (acct, txn)) in items.iter().enumerate() {
        last_idx.insert((*acct, txn.external_id.as_str()), i);
    }

    let n = last_idx.len();
    let mut account_ids = Vec::with_capacity(n);
    let mut spent_ons = Vec::with_capacity(n);
    let mut kinds = Vec::with_capacity(n);
    let mut amounts = Vec::with_capacity(n);
    let mut descriptions = Vec::with_capacity(n);
    let mut external_ids = Vec::with_capacity(n);
    let mut provider_metas = Vec::with_capacity(n);
    let mut booked_ons = Vec::with_capacity(n);

    for (i, (acct, txn)) in items.iter().enumerate() {
        if last_idx.get(&(*acct, txn.external_id.as_str())) == Some(&i) {
            account_ids.push(*acct);
            spent_ons.push(txn.spent_on);
            kinds.push(txn.kind.clone());
            amounts.push(txn.amount);
            descriptions.push(txn.description.clone());
            external_ids.push(txn.external_id.clone());
            provider_metas.push(txn.provider_meta.clone());
            booked_ons.push(txn.booked_on);
        }
    }

    let rows = sqlx::query_scalar!(
        r#"
        insert into transaction
            (account_id, spent_on, type, amount,
             description, external_id, provider_meta, booked_on)
        select u.account_id, u.spent_on, u.kind, u.amount,
               u.description, u.external_id, u.provider_meta, u.booked_on
        from unnest(
            $1::uuid[], $2::date[], $3::text[], $4::numeric[],
            $5::text[], $6::text[], $7::jsonb[], $8::date[]
        ) as u(account_id, spent_on, kind, amount, description, external_id, provider_meta, booked_on)
        on conflict (account_id, external_id) where external_id is not null
        do update set
            spent_on      = excluded.spent_on,
            type          = excluded.type,
            amount        = excluded.amount,
            description   = excluded.description,
            booked_on     = excluded.booked_on,
            provider_meta = excluded.provider_meta
        where (transaction.spent_on, transaction.type, transaction.amount,
               transaction.description, transaction.booked_on, transaction.provider_meta)
           is distinct from
              (excluded.spent_on, excluded.type, excluded.amount,
               excluded.description, excluded.booked_on, excluded.provider_meta)
        returning (xmax = 0) as "inserted!"
        "#,
        &account_ids,
        &spent_ons,
        &kinds,
        &amounts,
        &descriptions as &[Option<String>],
        &external_ids,
        &provider_metas,
        &booked_ons as &[Option<chrono::NaiveDate>],
    )
    .fetch_all(&mut *conn)
    .await?;

    let mut inserted = 0;
    let mut updated = 0;
    for was_inserted in rows {
        if was_inserted {
            inserted += 1;
        } else {
            updated += 1;
        }
    }
    Ok(BatchTxnCounts { inserted, updated })
}

pub async fn upsert_transaction(
    conn: &mut sqlx::PgConnection,
    account_id: Uuid,
    txn: &CanonicalTransaction,
) -> Result<TxnWrite, CoreError> {
    // `xmax = 0` only for a fresh insert: one round trip tells insert from update.
    let inserted = sqlx::query_scalar!(
        r#"
        insert into transaction
            (account_id, spent_on, type, amount,
             description, external_id, provider_meta, booked_on)
        values ($1, $2, $3, $4, $5, $6, $7, $8)
        on conflict (account_id, external_id) where external_id is not null
        do update set
            spent_on      = excluded.spent_on,
            type          = excluded.type,
            amount        = excluded.amount,
            description   = excluded.description,
            booked_on     = excluded.booked_on,
            provider_meta = excluded.provider_meta
        returning (xmax = 0) as "inserted!"
        "#,
        account_id,
        txn.spent_on,
        txn.kind,
        txn.amount,
        txn.description,
        txn.external_id,
        txn.provider_meta,
        txn.booked_on,
    )
    .fetch_one(&mut *conn)
    .await?;

    Ok(if inserted {
        TxnWrite::Inserted
    } else {
        TxnWrite::Updated
    })
}
