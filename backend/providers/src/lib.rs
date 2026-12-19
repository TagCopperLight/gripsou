pub mod amundi;
pub mod bnp;
pub mod boursorama;
pub mod brandfetch;
pub(crate) mod composition;
pub mod jev;
pub mod powens;
pub mod registry;
pub mod yahoo;

pub(crate) fn json_decode_error(what: &str, e: &serde_json::Error) -> String {
    format!(
        "{what} decode error ({:?}) at line {} column {}",
        e.classify(),
        e.line(),
        e.column()
    )
}

pub(crate) async fn read_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    what: &str,
) -> Result<T, String> {
    let body = resp
        .text()
        .await
        .map_err(|e| gripsou_core::logs::error_chain(&e))?;
    serde_json::from_str(&body).map_err(|e| json_decode_error(what, &e))
}
