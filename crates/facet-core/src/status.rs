//! `status.json`: what `facetd` publishes for the app and the Shell extension. Written atomically (tmp + rename)
//! to `$RUNTIME_DIRECTORY/status.json` (`/run/facet/status.json` under systemd) on every change and every 5 s.

use serde::{Deserialize, Serialize};

pub const STATUS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DeviceStatus {
    /// e.g. "/dev/input/event20"; None while the device is absent (BLE pen asleep, resume in progress).
    pub node: Option<String>,
    /// true when facetd holds an exclusive grab (the desktop sees only Facet's clone).
    pub grabbed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Status {
    pub version: u32,
    pub facetd_version: String,
    /// Unix ms when this snapshot was written; readers treat > 15 s old as "facetd not running".
    pub written_ms: u64,
    pub mode: String,
    pub mode_label: String,
    pub default_mode: String,
    pub stylus: DeviceStatus,
    pub top_button: DeviceStatus,
    /// Path of the config in force and whether the last reload failed (the previous valid config stays active).
    pub config_path: String,
    pub config_error: Option<String>,
    /// Last top-button gesture seen: "top_single" | "top_double" | "top_hold".
    pub last_top: Option<String>,
    /// Counters since start, for the app's live view.
    pub frames: u64,
    pub wheel_steps: u64,
}

impl Status {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("Status always serializes")
    }
    pub fn from_json(s: &str) -> Result<Status, serde_json::Error> {
        serde_json::from_str(s)
    }
}
