use async_trait::async_trait;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct CategoryOption {
    pub id: Uuid,
    pub name: String,
    pub kind: crate::budget::vocab::CategoryKind,
    pub hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Example {
    pub description: String,
    pub amount: Decimal,
    pub currency: String,
    pub account_type: String,
    pub date: NaiveDate,
    pub category_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct CategorizeItem {
    pub key: Uuid,
    pub description: String,
    pub amount: Decimal,
    pub currency: String,
    pub account_type: String,
    pub date: NaiveDate,
    pub candidates: Vec<Uuid>,
    pub examples: Vec<Example>,
}

#[derive(Debug, Clone, Default)]
pub struct CategorizeRequest {
    pub categories: Vec<CategoryOption>,
    pub shared_examples: Vec<Example>,
    pub items: Vec<CategorizeItem>,
}

impl CategorizeRequest {
    pub fn category_name(&self, id: Uuid) -> Option<&str> {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub key: Uuid,
    pub category_id: Option<Uuid>,
    pub confidence: Option<Decimal>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub complete: bool,
}

impl Usage {
    pub fn known(tokens_in: i64, tokens_out: i64) -> Self {
        Self {
            tokens_in,
            tokens_out,
            complete: true,
        }
    }

    pub fn plus(self, other: Usage) -> Self {
        Self {
            tokens_in: self.tokens_in.saturating_add(other.tokens_in),
            tokens_out: self.tokens_out.saturating_add(other.tokens_out),
            complete: self.complete && other.complete,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CategorizeOutput {
    pub guesses: Vec<Guess>,
    pub usage: Usage,
    pub interrupted: Option<CategorizeError>,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum CategorizeError {
    #[error("rate limited")]
    RateLimited,
    #[error("{0}")]
    Other(String),
}

#[async_trait]
pub trait Categorizer: Send + Sync {
    fn key(&self) -> &str;
    fn model(&self) -> &str;
    fn batch_size(&self) -> usize;
    async fn categorize(
        &self,
        req: &CategorizeRequest,
    ) -> Result<CategorizeOutput, CategorizeError>;
    async fn models(&self) -> Result<Vec<String>, CategorizeError>;
}
