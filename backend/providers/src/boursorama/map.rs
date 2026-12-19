use gripsou_core::dto::Sector;
use serde::Deserialize;

use crate::composition::{Label, Vocabulary, french_country};

pub(crate) fn bare_ticker(symbol: &str) -> String {
    symbol.split('.').next().unwrap_or(symbol).to_string()
}

pub(crate) fn symbol_from_location(location: &str) -> Option<String> {
    location
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[derive(Deserialize)]
struct AmPoint {
    name: String,
    value: f64,
}

pub(crate) fn parse_amchart_data(html: &str, id: &str) -> Result<Vec<(String, f64)>, String> {
    let anchor = format!("\"valueField\":\"value\",\"id\":\"{id}\"");
    let Some(start) = html.find(&anchor) else {
        return Ok(Vec::new());
    };
    let unreadable = || format!("{id} chart unreadable");
    let rel = html[start..]
        .find("\"amChartData\":")
        .ok_or_else(unreadable)?;
    let after = start + rel + "\"amChartData\":".len();
    let open = after + html[after..].find('[').ok_or_else(unreadable)?;

    let bytes = html.as_bytes();
    let mut depth = 0i32;
    let mut end = None;
    for (i, &b) in bytes[open..].iter().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(open + i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end.ok_or_else(unreadable)?;

    let points: Vec<AmPoint> = serde_json::from_str(&html[open..end])
        .map_err(|e| format!("{id} chart unreadable: {e}"))?;
    Ok(points
        .into_iter()
        .map(|p| (p.name, p.value / 100.0))
        .collect())
}

pub(crate) const VOCABULARY: Vocabulary = Vocabulary {
    provider: "boursorama",
    country,
    sector,
};

fn country(label: &str) -> Option<Label<&'static str>> {
    match label {
        "Autres" => Some(Label::Rest),
        _ => french_country(label).map(Label::Known),
    }
}

fn sector(label: &str) -> Option<Label<Sector>> {
    let sector = match label {
        "Autres" => return Some(Label::Rest),
        "Technologie" => Sector::InformationTechnology,
        "Services de communication" | "Télécommunications" => Sector::CommunicationServices,
        "Biens de consommation cyclique" | "Biens de consommation cycliques" => {
            Sector::ConsumerDiscretionary
        }
        "Biens de consommation défensif"
        | "Biens de consommation défensifs"
        | "Biens de consommation défensive" => Sector::ConsumerStaples,
        "Santé" => Sector::HealthCare,
        "Industriels" | "Produits industriels" => Sector::Industrials,
        "Services publics" => Sector::Utilities,
        "Matières premières de base" | "Matières non énergétiques" => Sector::Materials,
        "Énergie" => Sector::Energy,
        "Finance" | "Services financiers" => Sector::Financials,
        "Immobilier" => Sector::RealEstate,
        _ => return None,
    };
    Some(Label::Known(sector))
}
