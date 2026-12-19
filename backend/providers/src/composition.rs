//! Turns a breakdown provider's own labels into gripsou's countries and sectors.

use gripsou_core::dto::{Composition, Sector};

/// What one provider's label means.
pub(crate) enum Label<T> {
    Known(T),
    /// The provider's own "other" line: left unlisted, like the rest of the fund.
    Rest,
}

/// Each provider's vocabulary: its country and sector labels.
pub(crate) struct Vocabulary {
    pub provider: &'static str,
    pub country: fn(&str) -> Option<Label<&'static str>>,
    pub sector: fn(&str) -> Option<Label<Sector>>,
}

impl Vocabulary {
    /// A label the vocabulary doesn't know is logged and left unlisted, so its weight shows as
    /// "other" rather than under a name that would split one country or sector in two. A label the
    /// provider sends twice in one chart names two different lines with nothing to tell them apart
    /// (Boursorama files Morningstar's consumer defensive sector as cyclical, and real estate as
    /// finance), so both are left unlisted rather than added under one wrong key.
    pub(crate) fn composition(
        &self,
        symbol: &str,
        countries: Vec<(String, f64)>,
        sectors: Vec<(String, f64)>,
    ) -> Composition {
        Composition::merged(
            self.known(symbol, "country", countries, |l| (self.country)(l))
                .map(|(code, w)| (code.to_string(), w)),
            self.known(symbol, "sector", sectors, |l| (self.sector)(l)),
        )
    }

    fn known<'a, T: 'a>(
        &'a self,
        symbol: &'a str,
        chart: &'static str,
        items: Vec<(String, f64)>,
        map: impl Fn(&str) -> Option<Label<T>> + 'a,
    ) -> impl Iterator<Item = (T, f64)> + 'a {
        let repeated: Vec<String> = items
            .iter()
            .enumerate()
            .filter(|(i, (label, _))| items[..*i].iter().any(|(l, _)| l == label))
            .map(|(_, (label, _))| label.clone())
            .collect();
        items
            .into_iter()
            .filter_map(move |(label, weight)| match map(&label) {
                _ if repeated.contains(&label) => None,
                Some(Label::Known(key)) => Some((key, weight)),
                Some(Label::Rest) => None,
                None => {
                    tracing::warn!(
                        provider = self.provider,
                        symbol,
                        chart,
                        label = %label,
                        "composition label unknown"
                    );
                    None
                }
            })
    }
}

/// Country names in French, as Boursorama and BNP Paribas write them.
pub(crate) fn french_country(label: &str) -> Option<&'static str> {
    Some(match label {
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn country(l: &str) -> Option<Label<&'static str>> {
        match l {
            "Corée" | "Corée du Sud" => Some(Label::Known("KR")),
            "Autres" => Some(Label::Rest),
            _ => None,
        }
    }

    fn sector(l: &str) -> Option<Label<Sector>> {
        match l {
            "Tech" => Some(Label::Known(Sector::InformationTechnology)),
            _ => None,
        }
    }

    const VOCAB: Vocabulary = Vocabulary {
        provider: "test",
        country,
        sector,
    };

    #[test]
    fn a_label_sent_twice_is_left_out_whole() {
        let c = VOCAB.composition(
            "X",
            vec![
                ("Corée".into(), 0.5),
                ("Corée".into(), 0.2),
                ("Corée du Sud".into(), 0.1),
            ],
            Vec::new(),
        );
        assert_eq!(c.countries.len(), 1);
        assert!((c.countries[0].weight - 0.1).abs() < 1e-9);
    }

    #[test]
    fn two_labels_of_one_country_are_one_line_and_unknown_or_rest_labels_are_left_out() {
        let c = VOCAB.composition(
            "X",
            vec![
                ("Corée".into(), 0.2),
                ("Corée du Sud".into(), 0.1),
                ("Autres".into(), 0.3),
                ("Atlantide".into(), 0.4),
            ],
            vec![("Tech".into(), 0.5), ("Mystère".into(), 0.5)],
        );
        assert_eq!(c.countries.len(), 1);
        assert_eq!(c.countries[0].country, "KR");
        assert!((c.countries[0].weight - 0.3).abs() < 1e-9);
        assert_eq!(c.sectors.len(), 1);
        assert_eq!(c.sectors[0].sector, Sector::InformationTechnology);
    }
}
