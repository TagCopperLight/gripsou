use gripsou_core::provider_config::ProviderKind;
use gripsou_providers::registry::{Context, Entry, PROVIDERS, Providers};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    pub role: gripsou_core::repo::user::Role,
    pub joined_at: i64,
    pub is_self: bool,
    pub avatar: Option<String>,
}

impl User {
    pub fn from_row(r: gripsou_core::repo::user::UserRow, current_id: uuid::Uuid) -> Self {
        User {
            is_self: r.id == current_id,
            id: r.id.to_string(),
            name: r.name,
            email: r.email,
            role: r.role,
            joined_at: r.created_at.timestamp_millis(),
            avatar: r.avatar,
        }
    }
}

#[derive(serde::Deserialize, TS)]
pub struct DeleteUserReq {
    pub email: String,
}

#[derive(Debug, Deserialize, TS)]
pub struct SetRoleReq {
    pub role: gripsou_core::repo::user::Role,
}

/// A secret's value is never sent, only whether it is set. `inUse` is `enabled` and `ready`.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub key: String,
    pub kind: ProviderKind,
    pub display_name: String,
    pub description: String,
    pub enabled: bool,
    pub ready: bool,
    pub in_use: bool,
    /// The address the bank console must allow, as the server sends it: the browser's can differ.
    pub return_address: Option<String>,
    pub fields: Vec<ProviderField>,
}

#[derive(Debug, Serialize, PartialEq, Eq, TS)]
#[serde(untagged)]
pub enum ProviderField {
    Plain {
        key: String,
        label: String,
        required: bool,
        #[ts(type = "false")]
        secret: bool,
        value: Option<String>,
    },
    Secret {
        key: String,
        label: String,
        required: bool,
        #[ts(type = "true")]
        secret: bool,
        set: bool,
    },
}

impl Provider {
    pub fn new(entry: &Entry, providers: &Providers, ctx: &Context) -> Self {
        let config = providers.config();
        let key = entry.key();
        let fields = entry
            .about
            .fields
            .iter()
            .map(|f| {
                let value = config.get(key, f.key);
                if f.secret {
                    ProviderField::Secret {
                        key: f.key.into(),
                        label: f.label.into(),
                        required: f.required,
                        secret: true,
                        set: value.is_some(),
                    }
                } else {
                    ProviderField::Plain {
                        key: f.key.into(),
                        label: f.label.into(),
                        required: f.required,
                        secret: false,
                        value: value.map(str::to_string),
                    }
                }
            })
            .collect();
        Provider {
            key: key.into(),
            kind: entry.kind(),
            display_name: entry.about.display_name.into(),
            description: entry.about.description.into(),
            enabled: providers.is_on(entry),
            ready: entry.ready(config),
            in_use: providers.in_use(entry),
            return_address: (entry.kind() == ProviderKind::Bank).then(|| ctx.callback_url()),
            fields,
        }
    }

    pub fn all(providers: &Providers, ctx: &Context) -> Vec<Self> {
        PROVIDERS
            .iter()
            .map(|e| Provider::new(e, providers, ctx))
            .collect()
    }
}

#[derive(Debug, Deserialize, TS)]
pub struct SetProviderReq {
    pub enabled: bool,
}

#[derive(Debug, Deserialize, TS)]
#[ts(optional_fields = nullable)]
pub struct SetProviderFieldReq {
    pub field: String,
    pub value: Option<String>,
}

#[derive(Debug, serde::Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InviteLinkResp {
    pub token: String,
}

/// `provider` is the categoriser in use, switched under Providers; `model: None` is its default.
#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "BudgetAiSettings")]
pub struct BudgetAiSettingsDto {
    pub provider: Option<&'static str>,
    pub model: Option<String>,
    pub default_model: Option<&'static str>,
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct SetBudgetAiSettingsReq {
    pub model: Option<String>,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "BudgetAiUsage")]
pub struct BudgetAiUsageDto {
    pub currency: &'static str,
    pub models: Vec<BudgetAiModelUsageDto>,
    pub total_cost: String,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "BudgetAiModelUsage")]
pub struct BudgetAiModelUsageDto {
    pub model: String,
    pub runs: i64,
    pub runs_without_usage: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub price_in: Option<String>,
    pub price_out: Option<String>,
    /// `None` when the model has no price entered.
    pub cost: Option<String>,
}

#[derive(Deserialize, TS)]
pub struct BudgetAiPriceReq {
    #[serde(rename = "in")]
    pub input: String,
    #[serde(rename = "out")]
    pub output: String,
}
