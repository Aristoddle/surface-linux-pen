//! The pen as the app describes it: four parts, what each does in plain words (taken from the config),
//! and what `status.json` lets the picture highlight. No UI here; `ui/pen_page.rs` only draws this.

use crate::edit::{EditModel, Gesture, GESTURES};
use crate::service::Service;
use facet_core::{DragAction, Status};

/// A part of the pen the user can tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotspot {
    Tip,
    Side,
    Eraser,
    Top,
}

impl Hotspot {
    pub const ALL: [Hotspot; 4] = [Hotspot::Tip, Hotspot::Side, Hotspot::Eraser, Hotspot::Top];

    pub fn title(self) -> &'static str {
        match self {
            Hotspot::Tip => "Tip",
            Hotspot::Side => "Side button",
            Hotspot::Eraser => "Eraser end",
            Hotspot::Top => "Top button",
        }
    }

    /// `FACET_HOTSPOT`: open this part's panel at start (development and screenshots).
    pub fn from_key(key: &str) -> Option<Hotspot> {
        match key.trim() {
            "tip" => Some(Hotspot::Tip),
            "side" => Some(Hotspot::Side),
            "eraser" => Some(Hotspot::Eraser),
            "top" => Some(Hotspot::Top),
            _ => None,
        }
    }

    /// Can the config change what this part does today?
    pub fn configurable(self) -> bool {
        matches!(self, Hotspot::Side | Hotspot::Top)
    }
}

/// Live pen state, for the picture to render from.
///
/// THE SEAM: status.json v1 carries none of this, so every field is None today and the picture draws no
/// live state. When the service starts publishing a pen stream, fill these in `PenLive::from_status` (or
/// from the stream's own reader) and the picture lights up; nothing else has to change.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PenLive {
    /// The pen is hovering within range of the screen.
    pub in_range: Option<bool>,
    /// The tip is touching the screen.
    pub tip_down: Option<bool>,
    /// Tip pressure, 0.0 to 1.0.
    pub pressure: Option<f32>,
    /// The side button is held.
    pub side_down: Option<bool>,
    /// The eraser end is the one near the screen.
    pub eraser: Option<bool>,
}

impl PenLive {
    /// Nothing live is reported yet: all None.
    pub fn from_status(_status: Option<&Status>) -> PenLive {
        PenLive::default()
    }

    pub fn reports_anything(&self) -> bool {
        *self != PenLive::default()
    }
}

/// What the picture highlights, all of it from status.json.
#[derive(Debug, Clone, PartialEq)]
pub struct PenView {
    /// False: the values below are last known, not current.
    pub running: bool,
    /// The mode the pen is in: (name, label to show).
    pub mode: Option<(String, String)>,
    /// The last top-button gesture the service saw.
    pub last_top: Option<Gesture>,
    pub live: PenLive,
}

pub fn view(service: &Service) -> PenView {
    let status = service.status();
    PenView {
        running: service.running(),
        mode: status.map(|s| (s.mode.clone(), if s.mode_label.is_empty() { s.mode.clone() } else { s.mode_label.clone() })),
        last_top: status.and_then(|s| s.last_top.as_deref()).and_then(Gesture::from_key),
        live: PenLive::from_status(status),
    }
}

impl PenView {
    /// "Mode: Zoom", or what is known instead.
    pub fn mode_line(&self) -> String {
        match (&self.mode, self.running) {
            (Some((_, label)), true) => format!("Mode: {label}"),
            (Some((_, label)), false) => format!("Last known mode: {label}"),
            (None, _) => "Mode unknown".to_string(),
        }
    }

    /// "Last gesture: Double click" for the top button, or None when there is nothing to say.
    pub fn last_top_line(&self) -> Option<String> {
        let g = self.last_top?;
        Some(if self.running { format!("Last gesture: {}", g.title()) } else { format!("Last known gesture: {}", g.title()) })
    }
}

pub const SIDE_ACTIONS: [DragAction; 3] = [DragAction::Passthrough, DragAction::Scroll, DragAction::Zoom];

pub fn side_title(a: DragAction) -> &'static str {
    match a {
        DragAction::Passthrough => "Right click",
        DragAction::Scroll => "Scroll",
        DragAction::Zoom => "Zoom",
    }
}

/// What holding the side button and dragging does, in a sentence or two.
pub fn side_explain(a: DragAction) -> &'static str {
    match a {
        DragAction::Passthrough => "The side button stays what the hardware sends: a right click.",
        DragAction::Scroll => "The page follows the pen, up/down and left/right. Side + tap without moving is still a right click.",
        DragAction::Zoom => "Drag up to zoom in, down to zoom out (Ctrl + wheel). Side + tap without moving is still a right click.",
    }
}

/// What one top-button gesture does in `mode`, as a sentence.
pub fn top_line(model: &EditModel, mode: &str, g: Gesture) -> String {
    let default = &model.draft.default_mode;
    let default_label = model.display_label(default);
    let Some(m) = model.draft.modes.get(mode) else { return "This mode no longer exists.".to_string() };
    if g == Gesture::Hold && mode != default {
        return format!("Returns to {default_label} (safety rule).");
    }
    match g.goto(m) {
        Some(target) if target == mode => format!("Stays in {}.", model.display_label(mode)),
        Some(target) => format!("Switches to {}.", model.display_label(target)),
        None if g == Gesture::Hold => format!("Does nothing here. In every other mode it returns to {default_label}."),
        None => "Does nothing.".to_string(),
    }
}

/// The engine's safety rule, in the words used everywhere in the app.
pub fn safety_rule(default_label: &str) -> String {
    format!("Holding the top button always returns to the default mode ({default_label}) from any other mode, whatever is configured. A mode can never trap the pen.")
}

/// The short line on a part's label in the picture, for the default mode.
pub fn summary(model: &EditModel, h: Hotspot) -> String {
    let default = model.draft.default_mode.clone();
    let Some(m) = model.draft.modes.get(&default) else { return String::new() };
    match h {
        Hotspot::Tip => "Draws".to_string(),
        Hotspot::Eraser => "Erases".to_string(),
        Hotspot::Side => match m.side_drag {
            DragAction::Passthrough => "Right click".to_string(),
            DragAction::Scroll => "Hold + drag: scroll".to_string(),
            DragAction::Zoom => "Hold + drag: zoom".to_string(),
        },
        Hotspot::Top => {
            let set: Vec<String> = GESTURES
                .iter()
                .filter_map(|g| g.goto(m).map(|t| format!("{}: {}", g.short(), model.display_label(t))))
                .collect();
            if set.is_empty() {
                "No gesture set".to_string()
            } else {
                set.join(" \u{00B7} ")
            }
        }
    }
}

/// What the tip and the eraser do. Fixed: the service passes them through and the config has no key for them.
pub fn fixed_explain(h: Hotspot) -> &'static str {
    match h {
        Hotspot::Tip => "Draws. Touching the screen with the tip goes straight to the app: ink, tap and drag, with pressure.",
        Hotspot::Eraser => "Erases. Flip the pen and touch the screen with this end: apps that support it erase.",
        Hotspot::Side | Hotspot::Top => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use facet_core::Config;

    const NOW: u64 = 1_797_280_003_000;

    fn live_fixture() -> EditModel {
        EditModel::new(Some(Config::parse(include_str!("../fixtures/facet.toml")).expect("live facet.toml parses")))
    }

    fn sample() -> EditModel {
        EditModel::new(Some(Config::parse(include_str!("../fixtures/facet-sample.toml")).expect("fixture parses")))
    }

    #[test]
    fn hotspots_have_names_and_keys() {
        assert_eq!(Hotspot::ALL.map(Hotspot::title), ["Tip", "Side button", "Eraser end", "Top button"]);
        assert_eq!(["tip", "side", "eraser", "top"].map(|k| Hotspot::from_key(k).unwrap()), Hotspot::ALL);
        assert_eq!(Hotspot::from_key("clip"), None);
        assert!(Hotspot::Side.configurable() && Hotspot::Top.configurable());
        assert!(!Hotspot::Tip.configurable() && !Hotspot::Eraser.configurable());
    }

    #[test]
    fn nothing_live_is_reported_yet() {
        let healthy = crate::service::classify(Ok(Some(include_str!("../fixtures/status-healthy.json"))), NOW);
        let live = PenLive::from_status(healthy.status());
        assert_eq!(live, PenLive { in_range: None, tip_down: None, pressure: None, side_down: None, eraser: None });
        assert!(!live.reports_anything());
        assert!(PenLive { side_down: Some(false), ..Default::default() }.reports_anything());
    }

    #[test]
    fn the_view_comes_from_the_status_file() {
        let healthy = crate::service::classify(Ok(Some(include_str!("../fixtures/status-healthy.json"))), NOW);
        let v = view(&healthy);
        assert!(v.running);
        assert_eq!(v.mode, Some(("zoom".into(), "Zoom".into())));
        assert_eq!(v.last_top, Some(Gesture::Double));
        assert_eq!(v.mode_line(), "Mode: Zoom");
        assert_eq!(v.last_top_line().as_deref(), Some("Last gesture: Double click"));

        let stale = view(&crate::service::classify(Ok(Some(include_str!("../fixtures/status-stale.json"))), NOW));
        assert!(!stale.running);
        assert_eq!(stale.mode_line(), "Last known mode: Ink");
        assert!(stale.last_top_line().is_none_or(|l| l.starts_with("Last known gesture")));

        let none = view(&Service::Missing);
        assert_eq!((none.mode.clone(), none.last_top), (None, None));
        assert_eq!(none.mode_line(), "Mode unknown");
        assert_eq!(none.last_top_line(), None);
    }

    #[test]
    fn an_unknown_gesture_key_is_not_highlighted() {
        let text = include_str!("../fixtures/status-healthy.json").replace("top_double", "top_triple");
        assert_eq!(view(&crate::service::classify(Ok(Some(&text)), NOW)).last_top, None);
    }

    #[test]
    fn the_installed_config_reads_in_plain_words() {
        let m = live_fixture();
        assert_eq!(summary(&m, Hotspot::Tip), "Draws");
        assert_eq!(summary(&m, Hotspot::Eraser), "Erases");
        assert_eq!(summary(&m, Hotspot::Side), "Hold + drag: scroll");
        assert_eq!(summary(&m, Hotspot::Top), "Double: Zoom");
        assert_eq!(top_line(&m, "ink", Gesture::Single), "Does nothing.");
        assert_eq!(top_line(&m, "ink", Gesture::Double), "Switches to Zoom.");
        assert_eq!(top_line(&m, "ink", Gesture::Hold), "Does nothing here. In every other mode it returns to Ink.");
        // outside the default mode Hold is the safety rule, whatever the file says
        assert_eq!(top_line(&m, "zoom", Gesture::Hold), "Returns to Ink (safety rule).");
        assert_eq!(top_line(&m, "zoom", Gesture::Double), "Switches to Ink.");
        assert_eq!(top_line(&m, "gone", Gesture::Single), "This mode no longer exists.");
    }

    #[test]
    fn summaries_follow_edits() {
        let mut m = sample();
        let d = m.draft.default_mode.clone();
        let mode = m.draft.modes.get_mut(&d).unwrap();
        mode.side_drag = DragAction::Passthrough;
        for g in GESTURES {
            g.set_goto(mode, None);
        }
        assert_eq!(summary(&m, Hotspot::Side), "Right click");
        assert_eq!(summary(&m, Hotspot::Top), "No gesture set");
        let mode = m.draft.modes.get_mut(&d).unwrap();
        mode.side_drag = DragAction::Zoom;
        Gesture::Single.set_goto(mode, Some("precise"));
        Gesture::Hold.set_goto(mode, Some(&d));
        assert_eq!(summary(&m, Hotspot::Side), "Hold + drag: zoom");
        assert_eq!(summary(&m, Hotspot::Top), "Single: Precise \u{00B7} Hold: Ink");
        assert_eq!(top_line(&m, &d, Gesture::Hold), "Stays in Ink.");
    }

    #[test]
    fn wording() {
        assert_eq!(SIDE_ACTIONS.map(side_title), ["Right click", "Scroll", "Zoom"]);
        assert!(side_explain(DragAction::Scroll).contains("still a right click"));
        assert!(safety_rule("Ink").contains("always returns to the default mode (Ink)"));
        assert!(fixed_explain(Hotspot::Tip).starts_with("Draws"));
        assert!(fixed_explain(Hotspot::Eraser).starts_with("Erases"));
    }
}
