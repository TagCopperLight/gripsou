use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::budget::vocab::{AiRunOutcome, CategoryKind};
use crate::categorize::{CategorizeError, CategorizeItem, CategorizeRequest, Categorizer};
use crate::categorize::{CategoryOption, Guess};
use crate::error::CoreError;
use crate::repo::budget::ai as repo;
use crate::repo::budget::ai::Decision;

pub fn candidates_for(amount: Decimal, categories: &[CategoryOption]) -> Vec<Uuid> {
    let side = if amount < Decimal::ZERO {
        CategoryKind::Expense
    } else if amount > Decimal::ZERO {
        CategoryKind::Income
    } else {
        return vec![];
    };
    categories
        .iter()
        .filter(|c| c.kind == side || c.kind == CategoryKind::Neutral)
        .map(|c| c.id)
        .collect()
}

pub fn decide(items: &[CategorizeItem], guesses: Vec<Guess>) -> Vec<Decision> {
    let mut by_key: HashMap<Uuid, Vec<Guess>> = HashMap::new();
    for g in guesses {
        by_key.entry(g.key).or_default().push(g);
    }
    items
        .iter()
        .filter_map(|item| {
            let mut found = by_key.remove(&item.key)?;
            let only = if found.len() == 1 { found.pop() } else { None };
            let valid = only.and_then(|g| {
                g.category_id
                    .filter(|c| item.candidates.contains(c))
                    .map(|c| (c, g.confidence))
            });
            Some(match valid {
                Some((category, confidence)) => Decision {
                    txn_id: item.key,
                    category_id: Some(category),
                    confidence: confidence.map(clamp_unit),
                },
                None => Decision {
                    txn_id: item.key,
                    category_id: None,
                    confidence: None,
                },
            })
        })
        .collect()
}

fn clamp_unit(d: Decimal) -> Decimal {
    d.max(Decimal::ZERO).min(Decimal::ONE)
}

const SHARED_EXAMPLES: i64 = 10;

#[derive(Debug)]
pub enum RunOutcome {
    Nothing,
    Finished {
        outcome: AiRunOutcome,
        items: i32,
        batches: i32,
    },
}

pub fn run_span(user_id: Uuid) -> tracing::Span {
    tracing::info_span!(
        "ai_run",
        user_id = %user_id,
        run_id = tracing::field::Empty,
        model = tracing::field::Empty,
    )
}

struct Tally {
    run_id: Uuid,
    batches: i32,
    items: i32,
}

pub async fn run_for_user(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    categorizer: &dyn Categorizer,
) -> Result<RunOutcome, CoreError> {
    let batch = categorizer.batch_size().max(1) as i64;
    let first = repo::work_chunk(pool, user_id, &[], batch).await?;
    if first.is_empty() {
        return Ok(RunOutcome::Nothing);
    }
    let model = format!("{}:{}", categorizer.key(), categorizer.model());
    let mut tally = Tally {
        run_id: repo::start_run(pool, user_id, &model).await?,
        batches: 0,
        items: 0,
    };
    let span = tracing::Span::current();
    span.record("run_id", tracing::field::display(tally.run_id));
    span.record("model", model.as_str());
    tracing::info!("ai run started");
    let result = run_chunks(pool, user_id, categorizer, first, batch, &mut tally).await;
    let (outcome, error) = match &result {
        Ok(None) => (AiRunOutcome::Ok, None),
        Ok(Some(CategorizeError::RateLimited)) => {
            (AiRunOutcome::Partial, Some("rate limited".to_string()))
        }
        Ok(Some(CategorizeError::Other(msg))) => (AiRunOutcome::Error, Some(msg.clone())),
        Err(e) => (AiRunOutcome::Error, Some(e.to_string())),
    };
    let closed = repo::finish_run(pool, tally.run_id, outcome, error.as_deref()).await;
    match (result, closed) {
        (Err(e), closed) => {
            if let Err(e2) = closed {
                tracing::error!(run_id = %tally.run_id, error = %crate::logs::error_chain(&e2), "ai run not closed");
            }
            Err(e)
        }
        (Ok(_), Err(e)) => {
            tracing::error!(run_id = %tally.run_id, error = %crate::logs::error_chain(&e), "ai run not closed");
            Err(e)
        }
        (Ok(_), Ok(())) => Ok(RunOutcome::Finished {
            outcome,
            items: tally.items,
            batches: tally.batches,
        }),
    }
}

async fn run_chunks(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    categorizer: &dyn Categorizer,
    first: Vec<repo::WorkRow>,
    batch: i64,
    tally: &mut Tally,
) -> Result<Option<CategorizeError>, CoreError> {
    let mut attempted: Vec<Uuid> = vec![];
    let categories = repo::active_categories(pool, user_id).await?;
    let shared = repo::recent_corrections(pool, user_id, SHARED_EXAMPLES).await?;
    let mut rows = first;
    while !rows.is_empty() {
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        let mut examples = repo::examples_for(pool, user_id, &ids).await?;
        let items = rows
            .into_iter()
            .map(|r| CategorizeItem {
                key: r.id,
                description: r.description.unwrap_or_default(),
                candidates: candidates_for(r.amount, &categories),
                examples: examples.remove(&r.id).unwrap_or_default(),
                amount: r.amount,
                currency: r.currency,
                account_type: r.account_type,
                date: r.day,
            })
            .collect();
        let req = CategorizeRequest {
            categories: categories.clone(),
            shared_examples: shared.clone(),
            items,
        };

        let out = match categorizer.categorize(&req).await {
            Ok(out) => out,
            Err(e) => return Ok(Some(e)),
        };
        tally.batches += 1;
        repo::record_usage(pool, tally.run_id, out.usage).await?;
        let decisions = decide(&req.items, out.guesses);
        let written = repo::write_decisions(pool, user_id, &decisions).await?;
        tally.items = tally
            .items
            .saturating_add(i32::try_from(written).unwrap_or(i32::MAX));
        if out.interrupted.is_some() {
            return Ok(out.interrupted);
        }
        attempted.extend(ids);
        rows = repo::work_chunk(pool, user_id, &attempted, batch).await?;
    }
    Ok(None)
}
