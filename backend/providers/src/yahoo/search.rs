pub(crate) struct Candidate {
    pub symbol: String,
    pub quote_type: String,
}

pub(crate) fn select_symbol(candidates: &[Candidate]) -> Option<String> {
    candidates
        .iter()
        .find(|c| c.quote_type == "EQUITY" || c.quote_type == "ETF")
        .map(|c| c.symbol.clone())
}
