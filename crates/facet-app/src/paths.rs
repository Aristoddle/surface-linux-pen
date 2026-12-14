//! Where the app reads and writes. Both paths have a development override.

use std::path::PathBuf;

pub const DEFAULT_STATUS: &str = "/run/facet/status.json";

/// `FACET_STATUS`, else `/run/facet/status.json`.
pub fn status_path(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    match env("FACET_STATUS") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(DEFAULT_STATUS),
    }
}

/// `FACET_CONFIG`, else `~/.config/facet/facet.toml`.
pub fn config_path(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    match env("FACET_CONFIG") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(env("HOME").unwrap_or_default()).join(".config/facet/facet.toml"),
    }
}

pub fn os_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn defaults_and_overrides() {
        assert_eq!(status_path(env(&[])), PathBuf::from("/run/facet/status.json"));
        assert_eq!(status_path(env(&[("FACET_STATUS", "/tmp/s.json")])), PathBuf::from("/tmp/s.json"));
        assert_eq!(config_path(env(&[("HOME", "/home/joe")])), PathBuf::from("/home/joe/.config/facet/facet.toml"));
        assert_eq!(config_path(env(&[("HOME", "/home/joe"), ("FACET_CONFIG", "/tmp/f.toml")])), PathBuf::from("/tmp/f.toml"));
        // an empty override is no override
        assert_eq!(status_path(env(&[("FACET_STATUS", "")])), PathBuf::from("/run/facet/status.json"));
    }
}
