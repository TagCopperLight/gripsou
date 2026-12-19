use anyhow::{Context, bail};

pub fn secret(name: &str) -> anyhow::Result<Option<String>> {
    read_secret(name, |var| std::env::var(var).ok())
}

fn read_secret(name: &str, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Option<String>> {
    let file_var = format!("{name}_FILE");
    match (var(&file_var), var(name)) {
        (Some(_), Some(_)) => bail!("set {name} or {file_var}, not both"),
        (Some(path), None) => {
            let content = std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read {file_var} ({path})"))?;
            Ok(Some(content.trim_end_matches(['\n', '\r']).to_string()))
        }
        (None, value) => Ok(value),
    }
}
