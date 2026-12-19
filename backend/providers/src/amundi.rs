//! Amundi's own breakdown of the index each of its funds tracks, from the API behind amundietf.fr
//! product pages. A swap fund holds a basket of unrelated stocks and earns its index through the
//! swap, so only the `INDEX_*` breakdowns describe it, never the fund's holdings.

use async_trait::async_trait;
use gripsou_core::dto::{Composition, InstrumentRef, Sector};
use gripsou_core::provider::{CompositionProvider, ProviderError};
use serde::Deserialize;

use crate::composition::{Label, Vocabulary};
use crate::registry::{About, Entry, Port};

const LIVE_BASE: &str = "https://www.amundietf.fr";
const COUNTRIES: &str = "INDEX_COUNTRIES";
const SECTORS: &str = "INDEX_SECTORS";

pub const PROVIDER: Entry = Entry {
    about: About {
        key: "amundi",
        display_name: "Amundi",
        description: "Country and sector breakdown of the index each Amundi fund tracks, swap-based funds included.",
        fields: &[],
    },
    port: Port::Composition(|_, _| Some(Box::new(AmundiCompositionProvider::new_default()))),
};

pub struct AmundiCompositionProvider {
    base_url: String,
    client: reqwest::Client,
}

impl AmundiCompositionProvider {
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
struct Answer {
    products: Vec<Product>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Product {
    break_downs: Vec<BreakDown>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BreakDown {
    aggregation_field: String,
    break_down_data: Vec<Line>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    aggregation_name: String,
    /// Already a ratio in 0..1.
    weight: f64,
}

#[async_trait]
impl CompositionProvider for AmundiCompositionProvider {
    fn key(&self) -> &str {
        PROVIDER.about.key
    }

    /// Amundi knows its funds by ISIN, so the ISIN is the symbol. A fund that isn't Amundi's gets
    /// an empty answer from `fetch_composition`, which hands it on.
    async fn resolve_symbol(
        &self,
        instrument: &InstrumentRef,
    ) -> Result<Option<String>, ProviderError> {
        Ok(instrument.isin.clone())
    }

    async fn fetch_composition(&self, isin: &str) -> Result<Composition, ProviderError> {
        let body = serde_json::json!({
            "context": { "countryCode": "FRA", "languageCode": "fr", "userProfileName": "RETAIL" },
            "productIds": [isin],
            "productType": "PRODUCT",
            "breakDown": { "aggregationFields": [COUNTRIES, SECTORS] },
        });
        let resp = self
            .client
            .post(format!("{}/mapi/ProductAPI/getProductsData", self.base_url))
            .json(&body)
            .send()
            .await
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?
            .error_for_status()
            .map_err(|e| ProviderError::Other(gripsou_core::logs::error_chain(&e)))?;
        let answer: Answer = crate::read_json(resp, "amundi products")
            .await
            .map_err(ProviderError::Other)?;

        let Some(product) = answer.products.into_iter().next() else {
            return Ok(Composition::default());
        };
        let mut countries = Vec::new();
        let mut sectors = Vec::new();
        for breakdown in product.break_downs {
            let into = match breakdown.aggregation_field.as_str() {
                COUNTRIES => &mut countries,
                SECTORS => &mut sectors,
                _ => continue,
            };
            into.extend(
                breakdown
                    .break_down_data
                    .into_iter()
                    .map(|l| (l.aggregation_name, l.weight)),
            );
        }
        Ok(VOCABULARY.composition(isin, countries, sectors))
    }
}

/// Amundi names countries in English and sectors with their GICS names.
const VOCABULARY: Vocabulary = Vocabulary {
    provider: "amundi",
    country,
    sector,
};

fn country(label: &str) -> Option<Label<&'static str>> {
    let code = match label {
        "Others" => return Some(Label::Rest),
        "Argentina" => "AR",
        "Australia" => "AU",
        "Austria" => "AT",
        "Belgium" => "BE",
        "Bermuda" => "BM",
        "Brazil" => "BR",
        "Canada" => "CA",
        "Cayman Island" | "Cayman Islands" => "KY",
        "Chile" => "CL",
        "China" => "CN",
        "Colombia" => "CO",
        "Czech Republic" => "CZ",
        "Denmark" => "DK",
        "Egypt" => "EG",
        "Finland" => "FI",
        "France" => "FR",
        "Germany" => "DE",
        "Greece" => "GR",
        "Hong Kong" => "HK",
        "Hungary" => "HU",
        "India" => "IN",
        "Indonesia" => "ID",
        "Ireland" => "IE",
        "Israel" => "IL",
        "Italy" => "IT",
        "Japan" => "JP",
        "Jersey" => "JE",
        "Kuwait" => "KW",
        "Luxembourg" => "LU",
        "Macau" => "MO",
        "Malaysia" => "MY",
        "Mexico" => "MX",
        "Netherlands" => "NL",
        "New Zealand" => "NZ",
        "Norway" => "NO",
        "Peru" => "PE",
        "Philippines" => "PH",
        "Poland" => "PL",
        "Portugal" => "PT",
        "Qatar" => "QA",
        "Saudi Arabia" => "SA",
        "Singapore" => "SG",
        "South Africa" => "ZA",
        "South Korea" => "KR",
        "Spain" => "ES",
        "Sweden" => "SE",
        "Switzerland" => "CH",
        "Taiwan" => "TW",
        "Thailand" => "TH",
        "Turkey" => "TR",
        "UAE" => "AE",
        "United Kingdom" => "GB",
        "United States" => "US",
        "Uruguay" => "UY",
        _ => return None,
    };
    Some(Label::Known(code))
}

fn sector(label: &str) -> Option<Label<Sector>> {
    let sector = match label {
        "Others" => return Some(Label::Rest),
        "Communication Services" => Sector::CommunicationServices,
        "Consumer Discretionary" => Sector::ConsumerDiscretionary,
        "Consumer Staples" => Sector::ConsumerStaples,
        "Energy" => Sector::Energy,
        "Financials" => Sector::Financials,
        "Health Care" => Sector::HealthCare,
        "Industrials" => Sector::Industrials,
        "Information Technology" => Sector::InformationTechnology,
        "Materials" => Sector::Materials,
        "Real Estate" => Sector::RealEstate,
        "Utilities" => Sector::Utilities,
        _ => return None,
    };
    Some(Label::Known(sector))
}
