//! Boursorama embeds the composition breakdowns as JSON for its pie charts, e.g.
//! `"brs":{...,"valueField":"value","id":"regional"}, ... "amChartData":[{"name":..,"value":..}]`
//! where `value` is already a percentage and `id` is `"regional"` (country) or `"sector"`.
//! Recheck those `id` anchors and the search redirect shape if Boursorama changes its pages.

use gripsou_core::dto::Sector;
use serde::Deserialize;

use crate::composition::{Label, Vocabulary};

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

/// Labels with weights as ratios in 0..1. `Ok(empty)` when the page has no such chart (not a tracker, or no
/// breakdown). `Err` when the anchor is there but its data can't be read: the layout changed, and
/// that must not be mistaken for "no composition".
pub(crate) fn parse_amchart_data(html: &str, id: &str) -> Result<Vec<(String, f64)>, String> {
    // Anchor on the full `valueField`+`id` pair: a stray `"id":"sector"` elsewhere must not match.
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

/// Boursorama shows Morningstar's sectors, in French, under more than one spelling. Its sector
/// chart also sends two different sectors under one label: they add up into that label's sector.
pub(crate) const VOCABULARY: Vocabulary = Vocabulary {
    provider: "boursorama",
    country,
    sector,
};

fn country(label: &str) -> Option<Label<&'static str>> {
    let code = match label {
        "Autres" => return Some(Label::Rest),
        "Afrique du Sud" => "ZA",
        "Allemagne" => "DE",
        "Arabie Saoudite" => "SA",
        "Argentine" => "AR",
        "Australie" => "AU",
        "Autriche" => "AT",
        "Belgique" => "BE",
        "Bermudes" => "BM",
        "Brésil" => "BR",
        "Canada" => "CA",
        "Chili" => "CL",
        "Chine" => "CN",
        "Colombie" => "CO",
        "Corée du Sud" => "KR",
        "Danemark" => "DK",
        "Egypte" | "Égypte" => "EG",
        "Emirats Arabes Unis" | "Émirats Arabes Unis" => "AE",
        "Espagne" => "ES",
        "Etats-Unis" | "États-Unis" => "US",
        "Finlande" => "FI",
        "France" => "FR",
        "Grèce" => "GR",
        "Hong Kong" => "HK",
        "Hongrie" => "HU",
        "Iles Caïmans" | "Îles Caïmans" => "KY",
        "Inde" => "IN",
        "Indonésie" => "ID",
        "Irlande" => "IE",
        "Israël" => "IL",
        "Italie" => "IT",
        "Japon" => "JP",
        "Jersey" => "JE",
        "Koweït" => "KW",
        "Luxembourg" => "LU",
        "Macao" => "MO",
        "Malaisie" => "MY",
        "Mexique" => "MX",
        "Norvège" => "NO",
        "Nouvelle-Zélande" => "NZ",
        "Pays-Bas" => "NL",
        "Pérou" => "PE",
        "Philippines" => "PH",
        "Pologne" => "PL",
        "Portugal" => "PT",
        "Qatar" => "QA",
        "République tchèque" => "CZ",
        "Royaume-Uni" => "GB",
        "Singapour" => "SG",
        "Suède" => "SE",
        "Suisse" => "CH",
        "Taiwan" | "Taïwan" => "TW",
        "Thaïlande" => "TH",
        "Turquie" => "TR",
        "Uruguay" => "UY",
        _ => return None,
    };
    Some(Label::Known(code))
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

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
      {"amChartConfig":{"brs":{"categoryField":"name","valueField":"value","id":"regional"}},"amChartData":[{"name":"Etats-Unis","value":97.55},{"name":"Pays-Bas","value":0.84}]}
      {"amChartConfig":{"brs":{"categoryField":"name","valueField":"value","id":"portfolio"}},"amChartData":[{"name":"Actions","value":100}]}
      {"amChartConfig":{"brs":{"categoryField":"name","valueField":"value","id":"sector"}},"amChartData":[{"name":"Technologie","value":58.53},{"name":"Biens de consommation défensive","value":4.2}]}
    "#;

    #[test]
    fn bare_ticker_strips_exchange_suffix() {
        assert_eq!(bare_ticker("PUST.PA"), "PUST");
        assert_eq!(bare_ticker("CW8"), "CW8");
    }

    #[test]
    fn symbol_from_location_takes_last_segment() {
        assert_eq!(
            symbol_from_location("/cours/1rTPUST/").as_deref(),
            Some("1rTPUST")
        );
        assert_eq!(
            symbol_from_location("/bourse/trackers/cours/1rTCW8").as_deref(),
            Some("1rTCW8")
        );
        assert_eq!(symbol_from_location("/"), None);
        assert_eq!(symbol_from_location(""), None);
    }

    #[test]
    fn parse_amchart_data_reads_regional_with_ratio_weights() {
        let a = parse_amchart_data(SAMPLE, "regional").unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].0, "Etats-Unis");
        assert!((a[0].1 - 0.9755).abs() < 1e-9);
        assert!((a[1].1 - 0.0084).abs() < 1e-9);
    }

    #[test]
    fn parse_amchart_data_reads_sector_and_decodes_unicode() {
        let a = parse_amchart_data(SAMPLE, "sector").unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].0, "Technologie");
        assert!((a[0].1 - 0.5853).abs() < 1e-9);
        assert_eq!(a[1].0, "Biens de consommation défensive");
    }

    #[test]
    fn a_repeated_sector_and_both_spellings_of_one_add_up_once() {
        let html = r#""valueField":"value","id":"sector"},"amChartData":[{"name":"Technologie","value":60.23},{"name":"Biens de consommation cycliques","value":10.05},{"name":"Biens de consommation cycliques","value":5.55},{"name":"Biens de consommation cyclique","value":1.0},{"name":"Finance","value":0.19}]"#;
        let c =
            VOCABULARY.composition("X", Vec::new(), parse_amchart_data(html, "sector").unwrap());
        let sectors: Vec<Sector> = c.sectors.iter().map(|s| s.sector).collect();
        assert_eq!(
            sectors,
            [
                Sector::InformationTechnology,
                Sector::ConsumerDiscretionary,
                Sector::Financials
            ]
        );
        assert!((c.sectors[1].weight - 0.166).abs() < 1e-9);
    }

    #[test]
    fn both_spellings_of_taiwan_are_taiwan() {
        for label in ["Taiwan", "Taïwan"] {
            assert!(matches!(country(label), Some(Label::Known("TW"))));
        }
    }

    #[test]
    fn parse_amchart_data_empty_for_missing_id() {
        assert!(parse_amchart_data(SAMPLE, "nope").unwrap().is_empty());
        assert!(
            parse_amchart_data("<html>no charts</html>", "regional")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn parse_amchart_data_errors_when_the_chart_is_present_but_unreadable() {
        let html = r#""valueField":"value","id":"regional"},"amChartData":[{"name":"US""#;
        assert!(parse_amchart_data(html, "regional").is_err());
    }
}
