//! `facet.toml`: the one config file the settings app edits and `facetd` reads (reloaded on change).
//!
//! Contract rules (both sides rely on them):
//! - Unknown keys are rejected, so a typo never silently does nothing.
//! - `Config::parse` validates every `goto` target; `facetd` keeps running the last valid config when a new file
//!   fails to parse, and reports the error in `status.json`.
//! - Safety rule enforced by the engine, not by config: in any mode other than `default_mode`, a top-button HOLD
//!   that the mode leaves unbound returns to `default_mode`. (A mode that binds HOLD to something else, as the
//!   default Nav does, relies on its own way back: the side double-click.)

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CONFIG_VERSION: u32 = 1;

/// What "hold the side button and move the pen in contact" does in a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DragAction {
    /// Side button behaves as the hardware does (GNOME: right click / secondary button).
    #[default]
    Passthrough,
    /// Drag the page: content follows the pen, vertical and horizontal.
    Scroll,
    /// Move up to zoom in, down to zoom out (Ctrl + wheel, which every GTK/Qt/browser app understands).
    Zoom,
}

/// What a button gesture does. Any combination may be set; they fire together.
///
/// ```toml
/// top_hold   = { keys = "Print" }                 # press a key chord
/// top_single = { run = "flatpak run com.github.flxzt.rnote" }   # start a program, as you
/// top_double = { open = "panel" }                 # open a Facet window
/// side_double = { goto = "nav" }                  # switch mode
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    /// Switch to this mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goto: Option<String>,
    /// Press and release a key chord, e.g. "ctrl+shift+s" or "Print" (names: `keys::parse_chord`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    /// Open a Facet window in the desktop session ("panel" = the pen panel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// Run this command line in the desktop session, as the user (never as root: facetd only reports it on the
    /// live feed, and `facet-session` runs it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    /// Short name shown in the HUD and the app, e.g. "Zoom".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub side_drag: DragAction,
    /// What dragging the TIP on the screen does with no button held. "passthrough" = the pen clicks and draws.
    /// "scroll" = a full mode switch, like Photoshop's hand tool: the tip only pans and never clicks, and side
    /// taps are swallowed too. Use the touchscreen or trackpad to click while in such a mode.
    #[serde(default)]
    pub tip_drag: DragAction,
    /// What dragging the ERASER end on the screen does. "passthrough" = erase, as the pen does by itself.
    /// "zoom" = up or right zooms in, down or left zooms out (needs no Bluetooth, unlike the top button).
    #[serde(default)]
    pub eraser_drag: DragAction,
    /// Two quick side-button clicks while hovering (the pen never touches the screen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_double: Option<Trigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_single: Option<Trigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_double: Option<Trigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_hold: Option<Trigger>,
    /// Return to `default_mode` after this many seconds without pen activity. Ignored for the default mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_s: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Tuning {
    /// Pen travel per wheel detent while scrolling.
    pub scroll_mm_per_detent: f64,
    /// Pen travel per wheel detent while zooming.
    pub zoom_mm_per_detent: f64,
    /// A side+tip contact that moves less than this is a click (side+tap), not a drag.
    pub drag_threshold_mm: f64,
    /// true: content follows the pen (touchscreen feel). false: wheel direction (pen down = scroll down).
    pub natural_scroll: bool,
    /// Tip feel. The raw pressure the lightest contact reports, as a fraction of the device range; it becomes 0.
    /// Measured on Joe's pen 2026-12-14: no contact ever reports below about 0.16.
    pub pressure_floor: f64,
    /// The raw pressure that counts as full pressure (a firm press reached about 0.82); it becomes 1.
    pub pressure_ceiling: f64,
    /// Curve between floor and ceiling: 1.0 linear, below 1 softer (more ink for less force), above 1 firmer.
    pub pressure_gamma: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            scroll_mm_per_detent: 4.0,
            zoom_mm_per_detent: 8.0,
            drag_threshold_mm: 1.5,
            natural_scroll: true,
            pressure_floor: 0.16,
            pressure_ceiling: 0.80,
            pressure_gamma: 1.0,
        }
    }
}

impl Tuning {
    /// Raw device pressure (0..=max) to the pressure apps see (1..=max while touching).
    pub fn map_pressure(&self, raw: i32, max: i32) -> i32 {
        if raw <= 0 || max <= 0 {
            return raw;
        }
        let span = (self.pressure_ceiling - self.pressure_floor).max(0.01);
        let f = ((raw as f64 / max as f64 - self.pressure_floor) / span).clamp(0.0, 1.0);
        ((f.powf(self.pressure_gamma) * max as f64).round() as i32).clamp(1, max)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub default_mode: String,
    #[serde(default)]
    pub tuning: Tuning,
    pub modes: BTreeMap<String, Mode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    Toml(String),
    Version(u32),
    MissingDefaultMode(String),
    UnknownGoto { mode: String, gesture: &'static str, target: String },
    BadKeys { mode: String, gesture: &'static str, part: String },
    BadTuning(&'static str),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Toml(e) => write!(f, "facet.toml does not parse: {e}"),
            ConfigError::Version(v) => write!(f, "facet.toml version {v} is not supported (want {CONFIG_VERSION})"),
            ConfigError::MissingDefaultMode(m) => write!(f, "default_mode \"{m}\" has no [modes.{m}] table"),
            ConfigError::UnknownGoto { mode, gesture, target } => {
                write!(f, "[modes.{mode}] {gesture}.goto = \"{target}\" names no mode")
            }
            ConfigError::BadKeys { mode, gesture, part } => {
                write!(f, "modes.{mode}.{gesture}: `{part}` is not a key (examples: \"ctrl+shift+s\", \"Print\", \"super+F5\")")
            }
            ConfigError::BadTuning(why) => write!(f, "[tuning] {why}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Mode {
    /// A full-switch ("hand tool") mode: the tip drags the page, so nothing the pen does in it is a click.
    /// True whenever `tip_drag` is not "passthrough".
    pub fn never_clicks(&self) -> bool {
        self.tip_drag != DragAction::Passthrough
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, ConfigError> {
        let cfg: Config = toml::from_str(text).map_err(|e| ConfigError::Toml(e.to_string()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("Config always serializes")
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.version != CONFIG_VERSION {
            return Err(ConfigError::Version(self.version));
        }
        if !self.modes.contains_key(&self.default_mode) {
            return Err(ConfigError::MissingDefaultMode(self.default_mode.clone()));
        }
        for (name, m) in &self.modes {
            for (gesture, t) in [
                ("side_double", &m.side_double),
                ("top_single", &m.top_single),
                ("top_double", &m.top_double),
                ("top_hold", &m.top_hold),
            ] {
                let Some(t) = t else { continue };
                if let Some(target) = &t.goto {
                    if !self.modes.contains_key(target) {
                        return Err(ConfigError::UnknownGoto { mode: name.clone(), gesture, target: target.clone() });
                    }
                }
                if let Some(chord) = &t.keys {
                    if let Err(part) = crate::keys::parse_chord(chord) {
                        return Err(ConfigError::BadKeys { mode: name.clone(), gesture, part });
                    }
                }
            }
        }
        let t = &self.tuning;
        if !(t.scroll_mm_per_detent > 0.0 && t.zoom_mm_per_detent > 0.0) {
            return Err(ConfigError::BadTuning("mm_per_detent values must be > 0"));
        }
        if !(t.drag_threshold_mm >= 0.0) {
            return Err(ConfigError::BadTuning("drag_threshold_mm must be >= 0"));
        }
        if !(t.pressure_floor >= 0.0 && t.pressure_ceiling <= 1.0 && t.pressure_ceiling - t.pressure_floor >= 0.05) {
            return Err(ConfigError::BadTuning("pressure_floor and pressure_ceiling must be 0..1 and at least 0.05 apart"));
        }
        if !(t.pressure_gamma >= 0.2 && t.pressure_gamma <= 5.0) {
            return Err(ConfigError::BadTuning("pressure_gamma must be between 0.2 and 5"));
        }
        Ok(())
    }

    pub fn mode(&self, name: &str) -> &Mode {
        self.modes.get(name).or_else(|| self.modes.get(&self.default_mode)).expect("validated: default mode exists")
    }
}

impl Default for Config {
    /// Joe's mapping (2026-12-14): Click, and one Nav mode (tip pans, side + swipe zooms) toggled by double-clicking
    /// the side button. A full mode switch: Nav never clicks. Top double-click opens the pen panel.
    fn default() -> Self {
        Config::parse(DEFAULT_TOML).expect("built-in default config is valid")
    }
}

pub const DEFAULT_TOML: &str = r#"
version = 1
default_mode = "click"

[tuning]
scroll_mm_per_detent = 4.0
zoom_mm_per_detent = 8.0
drag_threshold_mm = 1.5
natural_scroll = true
pressure_floor = 0.16              # lightest contact this pen reports (fraction of the range) -> 0
pressure_ceiling = 0.80            # a firm press -> full pressure
pressure_gamma = 1.0               # <1 softer tip, >1 firmer

# Two modes. Double-click the SIDE button (pen hovering) to switch; no pen flip needed.
# Top (eraser) button: double-click opens the pen panel, hold takes a screenshot (GNOME's screenshot UI).
# Every gesture (side_double, top_single, top_double, top_hold) can be bound to any mix of:
#   goto = "mode"   keys = "ctrl+shift+s"   run = "any command"   open = "panel"
# top_single is free.

[modes.click]
label = "Click"
side_drag = "passthrough"          # side button = right click under the pen
side_double = { goto = "nav" }
top_double = { open = "panel" }
top_hold = { keys = "Print" }

[modes.nav]
label = "Nav"
tip_drag = "scroll"                # the tip pans the page and never clicks
side_drag = "zoom"                 # hold side: swipe up = zoom in, down = zoom out (press it mid-drag too)
eraser_drag = "zoom"               # the eraser end zooms too: up/right = in, down/left = out
side_double = { goto = "click" }
top_double = { open = "panel" }
top_hold = { keys = "Print" }
"#;
