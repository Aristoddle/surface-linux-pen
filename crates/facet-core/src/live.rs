//! Live pen state: one JSON object per line on the unix socket `$RUNTIME_DIRECTORY/live.sock`
//! (`/run/facet/live.sock`, mode 0666). facetd sends a line on every button/contact change, every top-button
//! gesture, every mode change, and at most every 16 ms while the pen moves. Clients only read.

use serde::{Deserialize, Serialize};

pub const LIVE_SOCKET: &str = "live.sock";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PenLive {
    pub t_ms: u64,
    /// Pen (either end) is within hover range of the screen.
    pub in_range: bool,
    pub touching: bool,
    /// The eraser end is the one near the screen.
    pub eraser: bool,
    pub side: bool,
    /// 0.0..=1.0 after the tip-feel curve (tuning.pressure_*): what apps receive.
    pub pressure: f32,
    /// 0.0..=1.0 across the screen, origin top-left.
    pub x: f32,
    pub y: f32,
    pub mode: String,
    /// "top_single" | "top_double" | "top_hold"; `top_seq` increases by one per gesture, so a repeat is visible.
    pub last_top: Option<String>,
    pub top_seq: u64,
    /// The pen's Bluetooth link (top button only) is up. False while the pen sleeps: one top click wakes it.
    #[serde(default)]
    pub top_connected: bool,
    /// A request for the desktop session, from a gesture bound to `open` / `run`. `session_seq` increases by
    /// one per request; `facet-session` acts when it sees the number go up.
    #[serde(default)]
    pub session_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_open: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_run: Option<String>,
}

impl PenLive {
    pub fn to_line(&self) -> String {
        let mut s = serde_json::to_string(self).expect("PenLive always serializes");
        s.push('\n');
        s
    }
    pub fn from_line(s: &str) -> Result<PenLive, serde_json::Error> {
        serde_json::from_str(s.trim())
    }
}
