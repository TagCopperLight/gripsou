use anyhow::{Context, bail};

/// Reads the secret `name` from the file named by `<name>_FILE` (as Docker and
/// systemd mount them), or else from `name` itself.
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

#[cfg(test)]
mod tests {
    use super::read_secret;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn reads_the_file_without_its_trailing_newline() {
        let path = std::env::temp_dir().join(format!("gripsou-secret-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, "s3cret\n").unwrap();
        let got = read_secret("KEY", vars(&[("KEY_FILE", path.to_str().unwrap())])).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(got.as_deref(), Some("s3cret"));
    }

    #[test]
    fn falls_back_to_the_variable() {
        let got = read_secret("KEY", vars(&[("KEY", "plain")])).unwrap();
        assert_eq!(got.as_deref(), Some("plain"));
        assert_eq!(read_secret("KEY", vars(&[])).unwrap(), None);
    }

    #[test]
    fn refuses_both_and_a_missing_file() {
        assert!(read_secret("KEY", vars(&[("KEY", "a"), ("KEY_FILE", "/x")])).is_err());
        assert!(read_secret("KEY", vars(&[("KEY_FILE", "/nonexistent/gripsou")])).is_err());
    }
}
