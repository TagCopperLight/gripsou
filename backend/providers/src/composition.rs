use gripsou_core::dto::{Composition, Sector};

pub(crate) enum Label<T> {
    Known(T),
    Rest,
}

pub(crate) struct Vocabulary {
    pub provider: &'static str,
    pub country: fn(&str) -> Option<Label<&'static str>>,
    pub sector: fn(&str) -> Option<Label<Sector>>,
}

impl Vocabulary {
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
