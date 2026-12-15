//! Is the pen service alive? Pure classification of `status.json` text against a clock.

use facet_core::status::STATUS_VERSION;
use facet_core::Status;
use std::path::Path;

/// `status.rs`: "readers treat > 15 s old as facetd not running".
pub const STALE_AFTER_MS: u64 = 15_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Service {
    /// No status file: the service has never run in this boot, or is stopped.
    Missing,
    /// The file exists but cannot be read or is not a status snapshot.
    Unreadable(String),
    /// A snapshot older than 15 s: the service stopped writing. The snapshot is last-known data.
    Stale { status: Status, age_ms: u64 },
    Live { status: Status, age_ms: u64 },
}

impl Service {
    /// What to tell the user after a successful Save. A stopped service does not reload anything.
    pub fn saved_notice(&self) -> &'static str {
        if self.running() {
            "Saved. The pen service reloads the file on change."
        } else {
            "Saved. The pen service is not running; it reads this file when it starts."
        }
    }

    pub fn running(&self) -> bool {
        matches!(self, Service::Live { .. })
    }

    /// The snapshot, live or last-known.
    pub fn status(&self) -> Option<&Status> {
        match self {
            Service::Live { status, .. } | Service::Stale { status, .. } => Some(status),
            _ => None,
        }
    }

    /// Why the service counts as not running, for the header banner. None while live.
    pub fn not_running_detail(&self, path: &Path) -> Option<String> {
        match self {
            Service::Live { .. } => None,
            Service::Missing => Some(format!("No status file at {}.", crate::paths::shown(path))),
            Service::Unreadable(e) => Some(format!("{} is not readable as a status snapshot: {e}", crate::paths::shown(path))),
            Service::Stale { age_ms, .. } => Some(format!("Last status update was {} ago. Values below are last known.", human_age(*age_ms))),
        }
    }
}

/// `text` is the file content, or None when the file does not exist.
pub fn classify(text: Result<Option<&str>, String>, now_ms: u64) -> Service {
    let text = match text {
        Err(e) => return Service::Unreadable(e),
        Ok(None) => return Service::Missing,
        Ok(Some(t)) => t,
    };
    match Status::from_json(text) {
        Err(e) => Service::Unreadable(e.to_string()),
        Ok(status) => {
            // A snapshot stamped in the future (clock step) counts as fresh, not as ancient.
            let age_ms = now_ms.saturating_sub(status.written_ms);
            if age_ms > STALE_AFTER_MS {
                Service::Stale { status, age_ms }
            } else {
                Service::Live { status, age_ms }
            }
        }
    }
}

pub fn read(path: &Path, now_ms: u64) -> Service {
    match std::fs::read_to_string(path) {
        Ok(t) => classify(Ok(Some(&t)), now_ms),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => classify(Ok(None), now_ms),
        Err(e) => classify(Err(e.to_string()), now_ms),
    }
}

/// Set when the service writes a status format this app was not built for.
pub fn version_note(s: &Status) -> Option<String> {
    (s.version != STATUS_VERSION).then(|| format!("Status format v{} (this app expects v{STATUS_VERSION}); some values may be wrong.", s.version))
}

/// Set when the service is reading a different config file than the one this app edits.
pub fn config_path_note(s: &Status, editing: &Path) -> Option<String> {
    (!s.config_path.is_empty() && Path::new(&s.config_path) != editing)
        .then(|| format!("The service reads {}, but this app is editing {}.", crate::paths::shown(Path::new(&s.config_path)), crate::paths::shown(editing)))
}

pub fn gesture_title(key: &str) -> &str {
    match key {
        "top_single" => "Single click",
        "top_double" => "Double click",
        "top_hold" => "Hold",
        "side_double" => "Side double-click",
        other => other,
    }
}

pub fn human_age(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=89 => format!("{s} s"),
        90..=5399 => format!("{} min", (s + 30) / 60),
        5400..=172_799 => format!("{} h", (s + 1800) / 3600),
        _ => format!("{} days", s / 86_400),
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEALTHY: &str = include_str!("../fixtures/status-healthy.json");
    const STALE: &str = include_str!("../fixtures/status-stale.json");
    const CONFIG_ERROR: &str = include_str!("../fixtures/status-config-error.json");
    /// The clock the fixtures were written against (see fixtures/README-app.md).
    const NOW: u64 = 1_797_280_003_000;

    #[test]
    fn healthy_fixture_is_live() {
        let s = classify(Ok(Some(HEALTHY)), NOW);
        assert!(s.running());
        let st = s.status().unwrap();
        assert_eq!((st.mode.as_str(), st.mode_label.as_str()), ("nav", "Nav"));
        assert_ne!(st.mode, st.default_mode);
        assert!(st.stylus.grabbed && st.top_button.grabbed);
        assert_eq!(st.last_top.as_deref(), Some("top_double"));
        assert_eq!(st.config_error, None);
        assert_eq!(version_note(st), None);
    }

    #[test]
    fn stale_fixture_is_not_running_but_keeps_last_known_values() {
        let s = classify(Ok(Some(STALE)), NOW);
        assert!(!s.running());
        assert!(matches!(s, Service::Stale { age_ms, .. } if age_ms > STALE_AFTER_MS));
        let st = s.status().unwrap();
        assert_eq!(st.mode, st.default_mode);
        assert!(s.not_running_detail(Path::new("/run/facet/status.json")).unwrap().contains("ago"));
    }

    #[test]
    fn config_error_fixture_carries_the_error_while_live() {
        let s = classify(Ok(Some(CONFIG_ERROR)), NOW);
        assert!(s.running());
        assert!(s.status().unwrap().config_error.as_deref().unwrap().contains("is not a key"));
    }

    #[test]
    fn fifteen_seconds_is_the_boundary() {
        let at = |age: u64| classify(Ok(Some(HEALTHY)), 1_797_280_000_000 + age).running();
        assert!(at(0));
        assert!(at(15_000), "exactly 15 s is still running");
        assert!(!at(15_001), "older than 15 s is not");
        // written in the future: fresh
        assert!(classify(Ok(Some(HEALTHY)), 1_000).running());
    }

    #[test]
    fn missing_and_garbage_are_not_running() {
        assert_eq!(classify(Ok(None), NOW), Service::Missing);
        assert!(matches!(classify(Ok(Some("{ not json")), NOW), Service::Unreadable(_)));
        assert!(matches!(classify(Ok(Some("{}")), NOW), Service::Unreadable(_)));
        assert!(matches!(classify(Err("permission denied".into()), NOW), Service::Unreadable(_)));
        let p = std::env::temp_dir().join("facet-app-no-such-status.json");
        assert_eq!(read(&p, NOW), Service::Missing);
    }

    #[test]
    fn notes() {
        let mut st = classify(Ok(Some(HEALTHY)), NOW).status().unwrap().clone();
        assert_eq!(config_path_note(&st, Path::new("/home/user/.config/facet/facet.toml")), None);
        assert!(config_path_note(&st, Path::new("/tmp/other.toml")).is_some());
        st.version = 2;
        assert!(version_note(&st).is_some());
        assert_eq!(human_age(61_000), "61 s");
        assert_eq!(human_age(600_000), "10 min");
        assert_eq!(gesture_title("top_hold"), "Hold");
    }

    /// The files captured from the running service on real hardware must stay readable through the contract.
    #[test]
    fn live_surface_fixtures_parse_through_facet_core() {
        let status = facet_core::Status::from_json(include_str!("../fixtures/status.json")).expect("live status.json parses");
        assert!(!status.mode.is_empty() && !status.default_mode.is_empty());
        let config = facet_core::Config::parse(include_str!("../fixtures/facet.toml")).expect("live facet.toml parses");
        assert!(config.modes.contains_key(&config.default_mode));
        assert!(config.modes.contains_key(&status.mode), "the reported mode exists in the installed config");
        // Round trip: what the app would write back is still a valid config with the same meaning.
        assert_eq!(facet_core::Config::parse(&config.to_toml()).expect("round trip parses"), config);
    }

    #[test]
    fn saved_notice_does_not_promise_a_reload_when_the_service_is_stopped() {
        let live = classify(Ok(Some(HEALTHY)), NOW);
        let stale = classify(Ok(Some(STALE)), NOW);
        let missing = classify(Ok(None), NOW);
        assert!(live.running() && live.saved_notice().contains("reloads"));
        for s in [stale, missing] {
            assert!(!s.running() && s.saved_notice().contains("not running"));
        }
    }
}
