//! BNP Paribas Asset Management's breakdown of the index each of its funds tracks, from the API
//! behind bnpparibas-am.com fund pages. Each line weighs both the index (`bench_value`) and the
//! fund's own basket (`ptf_value`); a swap fund's basket is unrelated stocks, so only the index
//! weight describes it.

use async_trait::async_trait;
use gripsou_core::dto::{Composition, InstrumentRef, Sector};
use gripsou_core::provider::{CompositionProvider, ProviderError};
use serde::Deserialize;

use crate::composition::{Label, Vocabulary, french_country};
use crate::registry::{About, Entry, Port};

const LIVE_BASE: &str = "https://api.bnpparibas-am.com";
/// The French retail investor's view of the site, in French.
const PROFILE: &str = "IP_FR-IND/FRE/FRA";
const COUNTRIES: &str = "FUNDSHEET_HOLDINGS_TITLE_BY_COUNTRY_BENCH";
const SECTORS: &str = "FUNDSHEET_HOLDINGS_TITLE_BY_SECTOR_BENCH";

pub const PROVIDER: Entry = Entry {
    about: About {
        key: "bnp",
        display_name: "BNP Paribas",
        description: "Country and sector breakdown of the index each BNP Paribas Easy fund tracks, swap-based funds included.",
        fields: &[],
    },
    port: Port::Composition(|_, _| Some(Box::new(BnpCompositionProvider::new_default()))),
};

pub struct BnpCompositionProvider {
    base_url: String,
    client: reqwest::Client,
}

impl BnpCompositionProvider {
    pub fn new(base_url: String) -> Self {
        Self {
            base_url,
            client: reqwest::Client::new(),
        }
    }

    pub fn new_default() -> Self {
        Self::new(LIVE_BASE.to_string())
    }
}

#[derive(Deserialize)]
struct Fundsheet {
    fundshare_id: String,
}

#[derive(Deserialize)]
struct Refusal {
    key: String,
}

/// A share id BNP doesn't know gets `{}`.
#[derive(Deserialize)]
struct Holdings {
    #[serde(default)]
    breakdowns: Vec<Breakdown>,
}

#[derive(Deserialize)]
struct Breakdown {
    labels: Labels,
    level_1_breakdowns: Vec<Line>,
}

#[derive(Deserialize)]
struct Labels {
    header: String,
}

#[derive(Deserialize)]
struct Line {
    label: String,
    /// Already a ratio in 0..1.
    bench_value: Option<f64>,
}

fn other(e: impl std::error::Error + 'static) -> ProviderError {
    ProviderError::Other(gripsou_core::logs::error_chain(&e))
}

#[async_trait]
impl CompositionProvider for BnpCompositionProvider {
    fn key(&self) -> &str {
        PROVIDER.about.key
    }

    /// BNP's breakdowns are filed under its own share id, which its fund sheet gives for an ISIN.
    async fn resolve_symbol(
        &self,
        instrument: &InstrumentRef,
    ) -> Result<Option<String>, ProviderError> {
        let Some(isin) = &instrument.isin else {
            return Ok(None);
        };
        let resp = self
            .client
            .get(format!("{}/push/fundsheet/{PROFILE}/{isin}", self.base_url))
            .send()
            .await
            .map_err(other)?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            let refusal: Refusal = crate::read_json(resp, "bnp fundsheet")
                .await
                .map_err(ProviderError::Other)?;
            if refusal.key == "ENTITY_NOT_FOUND" {
                return Ok(None);
            }
            return Err(ProviderError::Other(format!(
                "bnp fundsheet refused: {}",
                refusal.key
            )));
        }
        let sheet: Fundsheet =
            crate::read_json(resp.error_for_status().map_err(other)?, "bnp fundsheet")
                .await
                .map_err(ProviderError::Other)?;
        Ok(Some(sheet.fundshare_id))
    }

    /// A fund needs both charts: BNP gives no country chart for some funds (its S&P 500 one), and
    /// the next provider's countries beat none.
    async fn fetch_composition(&self, share_id: &str) -> Result<Composition, ProviderError> {
        let resp = self
            .client
            .get(format!("{}/push/holdings/FRE/{share_id}", self.base_url))
            .send()
            .await
            .map_err(other)?
            .error_for_status()
            .map_err(other)?;
        let holdings: Holdings = crate::read_json(resp, "bnp holdings")
            .await
            .map_err(ProviderError::Other)?;

        let mut countries = Vec::new();
        let mut sectors = Vec::new();
        for breakdown in holdings.breakdowns {
            let into = match breakdown.labels.header.as_str() {
                COUNTRIES => &mut countries,
                SECTORS => &mut sectors,
                _ => continue,
            };
            into.extend(
                breakdown
                    .level_1_breakdowns
                    .into_iter()
                    .filter_map(|l| Some((l.label, l.bench_value?))),
            );
        }
        if countries.is_empty() || sectors.is_empty() {
            return Ok(Composition::default());
        }
        Ok(VOCABULARY.composition(share_id, countries, sectors))
    }
}

/// BNP names countries in French and sectors with their GICS names in French.
const VOCABULARY: Vocabulary = Vocabulary {
    provider: "bnp",
    country,
    sector,
};

fn country(label: &str) -> Option<Label<&'static str>> {
    match label {
        // "Europe" is a region, and "Liquidités" the fund's cash: neither is one country.
        "Autres" | "Europe" | "Liquidités" => Some(Label::Rest),
        _ => french_country(label).map(Label::Known),
    }
}

fn sector(label: &str) -> Option<Label<Sector>> {
    let sector = match label {
        "Autres" | "Liquidités" => return Some(Label::Rest),
        "Services de communication" => Sector::CommunicationServices,
        "Consommation discrétionnaire" => Sector::ConsumerDiscretionary,
        "Consommation de base" => Sector::ConsumerStaples,
        "Energie" => Sector::Energy,
        "Finance" => Sector::Financials,
        "Santé" => Sector::HealthCare,
        "Industrie" => Sector::Industrials,
        "Technologie de l'Information" => Sector::InformationTechnology,
        "Matériaux" => Sector::Materials,
        "Services publics" => Sector::Utilities,
        _ => return None,
    };
    Some(Label::Known(sector))
}
