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

/// UI scale applied on top of what the desktop reports (`native`). `FACET_SCALE` wins (clamped to 0.75..=3.0).
/// On Linux the app makes up what the desktop leaves short of 1.5: the Surface Laptop panel is about 201 px per
/// inch, and GNOME may run it at 1.0, 1.33 or more. Elsewhere the desktop already scales, so 1.0.
pub fn ui_scale(env: impl Fn(&str) -> Option<String>, is_linux: bool, native: f32) -> f32 {
    match env("FACET_SCALE").and_then(|v| v.trim().parse::<f32>().ok()) {
        Some(v) if v.is_finite() && v > 0.0 => v.clamp(0.75, 3.0),
        _ if is_linux && native.is_finite() && native > 0.0 => (1.5 / native).clamp(1.0, 1.5),
        _ => 1.0,
    }
}

/// The window's size in UI points when nothing else is asked for, and the smallest it may be.
pub const WINDOW: [f32; 2] = [1100.0, 800.0];
pub const WINDOW_MIN: [f32; 2] = [860.0, 600.0];

/// `FACET_WINDOW=WxH` in UI points (development and screenshots, e.g. `1504x1003` = the Surface panel at 1.5).
pub fn window_size(env: impl Fn(&str) -> Option<String>) -> Option<[f32; 2]> {
    let v = env("FACET_WINDOW")?;
    let (w, h) = v.trim().split_once(['x', 'X'])?;
    let (w, h) = (w.parse::<f32>().ok()?, h.parse::<f32>().ok()?);
    (w >= 320.0 && h >= 240.0 && w <= 8000.0 && h <= 8000.0).then_some([w, h])
}

/// A path as shown to the user: the home directory is written `~`.
pub fn display(path: &std::path::Path, home: Option<&str>) -> String {
    match home.filter(|h| !h.is_empty() && *h != "/").and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// `display` with this process's home directory.
pub fn shown(path: &std::path::Path) -> String {
    display(path, os_env("HOME").as_deref())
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
    fn paths_under_home_are_shown_with_a_tilde() {
        use std::path::Path;
        assert_eq!(display(Path::new("/home/user/.config/facet/facet.toml"), Some("/home/user")), "~/.config/facet/facet.toml");
        assert_eq!(display(Path::new("/home/user"), Some("/home/user")), "~");
        assert_eq!(display(Path::new("/home/username/x"), Some("/home/user")), "/home/username/x", "a prefix of a name is not the home");
        assert_eq!(display(Path::new("/run/facet/status.json"), Some("/home/user")), "/run/facet/status.json");
        assert_eq!(display(Path::new("/etc/x"), None), "/etc/x");
        assert_eq!(display(Path::new("/etc/x"), Some("")), "/etc/x");
        assert_eq!(display(Path::new("/etc/x"), Some("/")), "/etc/x");
    }

    #[test]
    fn defaults_and_overrides() {
        assert_eq!(status_path(env(&[])), PathBuf::from("/run/facet/status.json"));
        assert_eq!(status_path(env(&[("FACET_STATUS", "/tmp/s.json")])), PathBuf::from("/tmp/s.json"));
        assert_eq!(config_path(env(&[("HOME", "/home/user")])), PathBuf::from("/home/user/.config/facet/facet.toml"));
        assert_eq!(config_path(env(&[("HOME", "/home/user"), ("FACET_CONFIG", "/tmp/f.toml")])), PathBuf::from("/tmp/f.toml"));
        // an empty override is no override
        assert_eq!(status_path(env(&[("FACET_STATUS", "")])), PathBuf::from("/run/facet/status.json"));
    }

    #[test]
    fn ui_scale_defaults_per_os_and_honours_a_sane_override() {
        assert_eq!(ui_scale(env(&[]), true, 1.0), 1.5);
        assert_eq!(ui_scale(env(&[]), false, 1.0), 1.0);
        // A desktop that already scales gets only the difference, and never less than 1.
        assert!((ui_scale(env(&[]), true, 4.0 / 3.0) - 1.125).abs() < 0.001);
        assert_eq!(ui_scale(env(&[]), true, 2.0), 1.0);
        assert_eq!(ui_scale(env(&[]), false, 2.0), 1.0);
        assert_eq!(ui_scale(env(&[("FACET_SCALE", "2")]), false, 1.0), 2.0);
        assert_eq!(ui_scale(env(&[("FACET_SCALE", "1.25")]), true, 1.0), 1.25);
        assert_eq!(ui_scale(env(&[("FACET_SCALE", "9")]), true, 1.0), 3.0);
        assert_eq!(ui_scale(env(&[("FACET_SCALE", "0.1")]), true, 1.0), 0.75);
        for bad in ["", "abc", "0", "-2", "NaN"] {
            assert_eq!(ui_scale(env(&[("FACET_SCALE", bad)]), true, 1.0), 1.5, "{bad}");
        }
    }

    #[test]
    fn window_size_parses_or_is_ignored() {
        assert_eq!(window_size(env(&[("FACET_WINDOW", "1504x1003")])), Some([1504.0, 1003.0]));
        for bad in ["", "1504", "axb", "10x10", "99999x100"] {
            assert_eq!(window_size(env(&[("FACET_WINDOW", bad)])), None, "{bad}");
        }
        assert_eq!(window_size(env(&[])), None);
    }
}
