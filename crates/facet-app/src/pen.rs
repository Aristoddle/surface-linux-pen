//! The pen as the app describes it: four parts, what each does in a mode in plain words (taken from the
//! config), and what the live feed and `status.json` let the picture show. No UI here; `ui/pen_page.rs` only
//! draws this.

use crate::edit::{self, EditModel, Gesture, TOP_GESTURES};
use crate::live::{Feed, Snapshot};
use crate::service::Service;
use facet_core::{DragAction, Mode, PenLive, Trigger};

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

    /// The gestures of this part that can be bound.
    pub fn gestures(self) -> &'static [Gesture] {
        match self {
            Hotspot::Side => &[Gesture::SideDouble],
            Hotspot::Top => &TOP_GESTURES,
            Hotspot::Tip | Hotspot::Eraser => &[],
        }
    }

    /// What touching the screen with this part does in `m` (the top button never touches the screen).
    pub fn drag(self, m: &Mode) -> Option<DragAction> {
        match self {
            Hotspot::Tip => Some(m.tip_drag),
            Hotspot::Side => Some(m.side_drag),
            Hotspot::Eraser => Some(m.eraser_drag),
            Hotspot::Top => None,
        }
    }

    pub fn set_drag(self, m: &mut Mode, a: DragAction) {
        match self {
            Hotspot::Tip => m.tip_drag = a,
            Hotspot::Side => m.side_drag = a,
            Hotspot::Eraser => m.eraser_drag = a,
            Hotspot::Top => {}
        }
    }

    /// The question the drag choice answers.
    pub fn drag_question(self) -> &'static str {
        match self {
            Hotspot::Tip => "What touching the screen with the tip does, with no button held.",
            Hotspot::Side => "What happens when you hold the side button and drag the pen on the screen.",
            Hotspot::Eraser => "What touching the screen with the eraser end does. Needs no Bluetooth, unlike the top button.",
            Hotspot::Top => "",
        }
    }

    /// The name of a drag choice on this part: "passthrough" is a different thing on each.
    pub fn drag_title(self, a: DragAction) -> &'static str {
        match (self, a) {
            (Hotspot::Tip, DragAction::Passthrough) => "Click and draw",
            (Hotspot::Side, DragAction::Passthrough) => "Right click",
            (Hotspot::Eraser, DragAction::Passthrough) => "Erase",
            (Hotspot::Top, _) => "",
            (_, DragAction::Scroll) => "Pan",
            (_, DragAction::Zoom) => "Zoom",
        }
    }

    /// What the part's current drag choice does in `m`, in a sentence or two.
    pub fn drag_explain(self, m: &Mode) -> &'static str {
        let never_clicks = edit::never_clicks(m);
        match self {
            Hotspot::Tip => match m.tip_drag {
                DragAction::Passthrough => "The pen clicks, drags and draws with pressure.",
                DragAction::Scroll => "The tip pans the page and never clicks: a full switch, like a hand tool. Use the touchscreen or trackpad to click while in this mode.",
                DragAction::Zoom => "The tip zooms (up = in, down = out) and never clicks: a full switch. Use the touchscreen or trackpad to click while in this mode.",
            },
            Hotspot::Side => match (m.side_drag, never_clicks) {
                (DragAction::Passthrough, false) => "The side button stays what the hardware sends: a right click, or a right drag.",
                (DragAction::Passthrough, true) => "Nothing: the tip never clicks in this mode, so side + tip does not right click either.",
                (DragAction::Scroll, false) => "The page follows the pen, up/down and left/right. Side + tap without moving is still a right click.",
                (DragAction::Zoom, false) => "Drag up to zoom in, down to zoom out (Ctrl + wheel). Side + tap without moving is still a right click.",
                (DragAction::Scroll, true) => "The page follows the pen. Press the side button during a drag to switch to this, release to switch back.",
                (DragAction::Zoom, true) => "Swipe up to zoom in, down to zoom out. Press the side button during a drag and the drag becomes a zoom; release and it is what the tip does again.",
            },
            Hotspot::Eraser => match m.eraser_drag {
                DragAction::Passthrough => "Erases, as the pen does by itself.",
                DragAction::Scroll => "The page follows the eraser end.",
                DragAction::Zoom => "Up or right zooms in, down or left zooms out.",
            },
            Hotspot::Top => "",
        }
    }
}

pub const DRAG_ACTIONS: [DragAction; 3] = [DragAction::Passthrough, DragAction::Scroll, DragAction::Zoom];

/// What the picture shows: the mode and last gesture (from the live feed when it is connected, else from
/// status.json), and the pen's live state.
#[derive(Debug, Clone, PartialEq)]
pub struct PenView {
    /// The pen service is running (status.json is fresh).
    pub running: bool,
    /// The live feed is connected (or a recording is playing): `live` is the pen's present state.
    pub connected: bool,
    /// The mode the pen is in: (name, label to show).
    pub mode: Option<(String, String)>,
    /// The last top-button gesture the service saw.
    pub last_top: Option<Gesture>,
    /// The newest line of the feed, while connected.
    pub live: Option<PenLive>,
    /// Why there is no live state, when there is none.
    pub feed_problem: Option<String>,
    /// status.json's word on the top button, for when the feed is not connected: Some(false) = no device.
    status_top_present: Option<bool>,
}

pub fn view(service: &Service, feed: &Snapshot, model: &EditModel) -> PenView {
    let status = service.status();
    let connected = matches!(feed.feed, Feed::Live | Feed::Replay { .. });
    let live = feed.latest.clone().filter(|_| connected);
    let label = |name: &str| match status {
        Some(s) if s.mode == name && !s.mode_label.is_empty() => s.mode_label.clone(),
        _ => model.display_label(name),
    };
    let mode = match (&live, status) {
        (Some(l), _) if !l.mode.is_empty() => Some((l.mode.clone(), label(&l.mode))),
        (_, Some(s)) => Some((s.mode.clone(), label(&s.mode))),
        _ => None,
    };
    let last_top = match &live {
        Some(l) => l.last_top.as_deref(),
        None => status.and_then(|s| s.last_top.as_deref()),
    }
    .and_then(Gesture::from_key);
    let feed_problem = match &feed.feed {
        Feed::Unavailable(why) => Some(why.clone()),
        Feed::Connecting => Some("Connecting to the live feed.".to_string()),
        Feed::Live | Feed::Replay { .. } => None,
    };
    PenView { running: service.running(), connected, mode, last_top, live, feed_problem, status_top_present: status.map(|s| s.top_button.node.is_some()) }
}

impl PenView {
    /// The values are current: from the feed, or from a fresh status file.
    pub fn current(&self) -> bool {
        self.live.is_some() || self.running
    }

    /// The mode's name as the config spells it, when known.
    pub fn mode_name(&self) -> Option<&str> {
        self.mode.as_ref().map(|(n, _)| n.as_str())
    }

    /// "Mode: Nav", or what is known instead.
    pub fn mode_line(&self) -> String {
        match (&self.mode, self.current()) {
            (Some((_, label)), true) => format!("Mode: {label}"),
            (Some((_, label)), false) => format!("Last known mode: {label}"),
            (None, _) => "Mode unknown".to_string(),
        }
    }

    /// "Last gesture: Double click" for the top button, or None when there is nothing to say.
    pub fn last_top_line(&self) -> Option<String> {
        let g = self.last_top?;
        Some(if self.current() { format!("Last gesture: {}", g.title()) } else { format!("Last known gesture: {}", g.title()) })
    }

    /// The part is in use right now: the tip or the eraser end is on the screen, the side button is held.
    /// The top button has no "held" state: the pen reports its gestures once, after release.
    pub fn lit(&self, h: Hotspot) -> bool {
        let Some(l) = &self.live else { return false };
        match h {
            Hotspot::Tip => l.touching && !l.eraser,
            Hotspot::Eraser => l.touching && l.eraser,
            Hotspot::Side => l.side,
            Hotspot::Top => false,
        }
    }

    /// Which end is within hover range of the screen, if either.
    pub fn hovering(&self) -> Option<Hotspot> {
        let l = self.live.as_ref().filter(|l| l.in_range)?;
        Some(if l.eraser { Hotspot::Eraser } else { Hotspot::Tip })
    }

    /// The pressure apps receive, 0..=1, while the feed is connected.
    pub fn pressure(&self) -> Option<f32> {
        self.live.as_ref().map(|l| if l.touching { l.pressure.clamp(0.0, 1.0) } else { 0.0 })
    }

    /// The top button's Bluetooth link: (awake, the line to show). None when nothing reports it.
    pub fn top_link(&self) -> Option<(bool, &'static str)> {
        match (&self.live, self.status_top_present) {
            (Some(l), _) if l.top_connected => Some((true, "Top button: connected")),
            (Some(_), _) => Some((false, "Top button: asleep. One click wakes it.")),
            (None, Some(true)) if self.running => Some((true, "Top button: connected")),
            (None, Some(false)) if self.running => Some((false, "Top button: asleep. One click wakes it.")),
            _ => None,
        }
    }
}

/// The mode the pen panel shows: the one picked by hand while it exists, else the pen's own mode, else the
/// default. `picked` is dropped by the page when the pen's mode changes, so the panel follows the pen.
pub fn shown_mode(model: &EditModel, picked: Option<&str>, pen_mode: Option<&str>) -> String {
    [picked, pen_mode].into_iter().flatten().find(|n| model.draft.modes.contains_key(*n)).unwrap_or(&model.draft.default_mode).to_string()
}

/// A trigger in two or three words, for the labels in the picture.
fn brief(t: &Trigger, model: &EditModel) -> String {
    let mut parts: Vec<String> = vec![];
    if let Some(k) = &t.keys {
        parts.push(k.clone());
    }
    if let Some(o) = &t.open {
        parts.push(edit::OPEN_TARGETS.iter().find(|(v, _)| v == o).map(|(_, n)| n.to_string()).unwrap_or_else(|| o.clone()));
    }
    if t.run.is_some() {
        parts.push("Command".to_string());
    }
    if let Some(g) = &t.goto {
        parts.push(model.display_label(g));
    }
    match parts.len() {
        0 => "Nothing".to_string(),
        1 => parts.remove(0),
        n => format!("{} +{}", parts[0], n - 1),
    }
}

/// The rows of a part's label in the picture, for `mode`: (when, what happens). "Touch" and "Hold" are what the
/// part does on the screen; the rest are its bindable gestures.
pub fn chip_rows(model: &EditModel, mode: &str, h: Hotspot) -> Vec<(&'static str, String)> {
    let Some(m) = model.draft.modes.get(mode) else { return vec![] };
    let mut rows = vec![];
    if let Some(a) = h.drag(m) {
        let nothing = h == Hotspot::Side && a == DragAction::Passthrough && edit::never_clicks(m);
        rows.push((if h == Hotspot::Side { "Hold" } else { "Touch" }, if nothing { "Nothing".to_string() } else { h.drag_title(a).to_string() }));
    }
    for g in h.gestures() {
        let what = match g.trigger(m) {
            Some(t) => brief(t, model),
            // An unbound hold away from the default mode is the way back.
            None if *g == Gesture::Hold && !model.is_default(mode) => model.display_label(&model.draft.default_mode),
            None => "Nothing".to_string(),
        };
        rows.push((g.short(), what));
    }
    rows
}

/// The short line on a part's label in the picture, for `mode`.
pub fn summary(model: &EditModel, mode: &str, h: Hotspot) -> String {
    let Some(m) = model.draft.modes.get(mode) else { return String::new() };
    let bound: Vec<String> = h.gestures().iter().filter_map(|g| g.trigger(m).map(|t| format!("{}: {}", g.short(), brief(t, model)))).collect();
    match h {
        Hotspot::Tip => match m.tip_drag {
            DragAction::Passthrough => "Clicks and draws",
            DragAction::Scroll => "Pans, never clicks",
            DragAction::Zoom => "Zooms, never clicks",
        }
        .to_string(),
        Hotspot::Eraser => match m.eraser_drag {
            DragAction::Passthrough => "Erases",
            DragAction::Scroll => "Pans",
            DragAction::Zoom => "Zooms",
        }
        .to_string(),
        Hotspot::Side => {
            let drag = match (m.side_drag, edit::never_clicks(m)) {
                (DragAction::Passthrough, false) => "Right click",
                (DragAction::Passthrough, true) => "No drag",
                (DragAction::Scroll, _) => "Held: pan",
                (DragAction::Zoom, _) => "Held: zoom",
            };
            std::iter::once(drag.to_string()).chain(bound).collect::<Vec<_>>().join(" \u{00B7} ")
        }
        Hotspot::Top => {
            if bound.is_empty() {
                "No gesture set".to_string()
            } else {
                bound.join(" \u{00B7} ")
            }
        }
    }
}

/// One row of a gesture's action list. Rows toggle on their own (a trigger can hold keys, a command, a window
/// and a mode switch together), except the mode switches, of which a gesture holds at most one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Clears everything.
    Nothing,
    /// Switch to this mode. A name that is no mode (a hand-edited file) still gets a row, so it can be seen.
    Goto(String),
    Keys,
    Run,
    /// Open this window (a value of `edit::OPEN_TARGETS`, or whatever a hand-edited file holds).
    Open(String),
}

/// The rows for gesture `g` in `m`: Nothing, one Switch per mode, Keys, Run, one Open per window.
pub fn action_list(g: Gesture, m: &Mode, modes: &[String]) -> Vec<Action> {
    let mut rows = vec![Action::Nothing];
    rows.extend(modes.iter().cloned().map(Action::Goto));
    if let Some(c) = g.goto(m).filter(|c| !modes.iter().any(|n| n == c)) {
        rows.push(Action::Goto(c.to_string()));
    }
    rows.extend([Action::Keys, Action::Run]);
    rows.extend(edit::OPEN_TARGETS.iter().map(|(v, _)| Action::Open(v.to_string())));
    if let Some(o) = g.open(m).filter(|o| !edit::OPEN_TARGETS.iter().any(|(v, _)| v == o)) {
        rows.push(Action::Open(o.to_string()));
    }
    rows
}

impl Action {
    /// The row's words. `label` turns a mode name into its label; `this` is the mode being edited.
    pub fn title(&self, this: &str, label: impl Fn(&str) -> String) -> String {
        match self {
            Action::Nothing => "Nothing".to_string(),
            Action::Goto(n) if n == this => format!("Switch to {} (this mode)", label(n)),
            Action::Goto(n) => format!("Switch to {}", label(n)),
            Action::Keys => "Press keys\u{2026}".to_string(),
            Action::Run => "Run a command\u{2026}".to_string(),
            Action::Open(v) => match edit::OPEN_TARGETS.iter().find(|(o, _)| o == v) {
                Some((_, name)) => format!("Open the {}", name.to_lowercase()),
                None => format!("Open \u{201C}{v}\u{201D}"),
            },
        }
    }

    /// The row is on in `m`.
    pub fn on(&self, g: Gesture, m: &Mode) -> bool {
        match self {
            Action::Nothing => g.trigger(m).is_none(),
            Action::Goto(n) => g.goto(m) == Some(n.as_str()),
            Action::Keys => g.keys(m).is_some(),
            Action::Run => g.run(m).is_some(),
            Action::Open(v) => g.open(m) == Some(v.as_str()),
        }
    }

    /// A row with a text field that opens under it: 0 = keys, 1 = command.
    pub fn field(&self) -> Option<usize> {
        match self {
            Action::Keys => Some(0),
            Action::Run => Some(1),
            _ => None,
        }
    }

    /// Tap the row. Nothing clears all; an on row turns off; an off Switch or Open row turns on (a Switch replaces
    /// the previous one). An off Keys or Run row stays off: it only opens its field, and typing turns it on.
    pub fn tap(&self, g: Gesture, m: &mut Mode) {
        let on = self.on(g, m);
        match self {
            Action::Nothing => {
                g.set_goto(m, None);
                g.set_keys(m, "");
                g.set_run(m, "");
                g.set_open(m, None);
            }
            Action::Goto(n) => g.set_goto(m, (!on).then_some(n.as_str())),
            Action::Keys if on => g.set_keys(m, ""),
            Action::Run if on => g.set_run(m, ""),
            Action::Keys | Action::Run => {}
            Action::Open(v) => g.set_open(m, (!on).then_some(v.as_str())),
        }
    }
}

/// The rules of the mapping that are easy to trip over, stated plainly, from the config as drafted.
pub fn rules(model: &EditModel) -> Vec<String> {
    let default = &model.draft.default_mode;
    let default_label = model.display_label(default);
    let mut out: Vec<String> = model
        .draft
        .modes
        .iter()
        .filter(|(_, m)| edit::never_clicks(m))
        .map(|(name, _)| format!("{} never clicks. Use the touchscreen or trackpad to click while in it.", model.display_label(name)))
        .collect();
    if model.draft.modes.len() > 1 {
        out.push(format!("If top hold is unbound in a mode other than {default_label}, it returns to {default_label}: there is always a way back."));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use facet_core::Config;

    const NOW: u64 = 1_797_280_003_000;

    fn sample() -> EditModel {
        EditModel::new(Some(Config::parse(include_str!("../fixtures/facet-sample.toml")).expect("fixture parses")))
    }

    /// (default mode, the other mode) of the sample.
    fn names(m: &EditModel) -> (String, String) {
        let home = m.draft.default_mode.clone();
        let other = m.mode_names().into_iter().find(|n| *n != home).expect("the sample has a second mode");
        (home, other)
    }

    fn healthy() -> Service {
        crate::service::classify(Ok(Some(include_str!("../fixtures/status-healthy.json"))), NOW)
    }

    fn feed(feed: Feed, latest: Option<PenLive>) -> Snapshot {
        Snapshot { feed, latest, connections: 1, received: 1, rejected: 0, last_problem: None }
    }

    fn off() -> Snapshot {
        feed(Feed::Unavailable("Nothing is listening.".into()), None)
    }

    #[test]
    fn hotspots_have_names_keys_and_gestures() {
        assert_eq!(Hotspot::ALL.map(Hotspot::title), ["Tip", "Side button", "Eraser end", "Top button"]);
        assert_eq!(["tip", "side", "eraser", "top"].map(|k| Hotspot::from_key(k).unwrap()), Hotspot::ALL);
        assert_eq!(Hotspot::from_key("clip"), None);
        assert_eq!(Hotspot::Side.gestures(), [Gesture::SideDouble]);
        assert_eq!(Hotspot::Top.gestures(), [Gesture::Single, Gesture::Double, Gesture::Hold]);
        assert!(Hotspot::Tip.gestures().is_empty() && Hotspot::Eraser.gestures().is_empty());
        // every gesture belongs to exactly one part
        for g in edit::GESTURES {
            assert_eq!(Hotspot::ALL.iter().filter(|h| h.gestures().contains(&g)).count(), 1);
        }
    }

    #[test]
    fn each_part_edits_its_own_drag_setting() {
        let mut m = Mode::default();
        Hotspot::Tip.set_drag(&mut m, DragAction::Scroll);
        Hotspot::Side.set_drag(&mut m, DragAction::Zoom);
        Hotspot::Eraser.set_drag(&mut m, DragAction::Zoom);
        Hotspot::Top.set_drag(&mut m, DragAction::Zoom);
        assert_eq!((m.tip_drag, m.side_drag, m.eraser_drag), (DragAction::Scroll, DragAction::Zoom, DragAction::Zoom));
        assert_eq!(Hotspot::ALL.map(|h| h.drag(&m)), [Some(DragAction::Scroll), Some(DragAction::Zoom), Some(DragAction::Zoom), None]);
        assert_eq!(DRAG_ACTIONS.map(|a| Hotspot::Tip.drag_title(a)), ["Click and draw", "Pan", "Zoom"]);
        assert_eq!(DRAG_ACTIONS.map(|a| Hotspot::Side.drag_title(a)), ["Right click", "Pan", "Zoom"]);
        assert_eq!(DRAG_ACTIONS.map(|a| Hotspot::Eraser.drag_title(a)), ["Erase", "Pan", "Zoom"]);
        assert!(Hotspot::Tip.drag_explain(&m).contains("never clicks"));
        assert!(Hotspot::Side.drag_explain(&m).contains("during a drag"));
        m.side_drag = DragAction::Passthrough;
        assert!(Hotspot::Side.drag_explain(&m).starts_with("Nothing"), "no right click in a mode that never clicks");
        assert!(Hotspot::Side.drag_explain(&Mode::default()).contains("right click"));
    }

    #[test]
    fn without_the_feed_the_view_comes_from_the_status_file() {
        let m = sample();
        let v = view(&healthy(), &off(), &m);
        assert!(v.running && !v.connected && v.current());
        let st = healthy().status().unwrap().clone();
        assert_eq!(v.mode, Some((st.mode.clone(), st.mode_label.clone())));
        assert_eq!(v.last_top, Some(Gesture::Double));
        assert_eq!(v.mode_line(), format!("Mode: {}", st.mode_label));
        assert_eq!(v.last_top_line().as_deref(), Some("Last gesture: Double click"));
        assert_eq!(v.feed_problem.as_deref(), Some("Nothing is listening."));
        assert!(Hotspot::ALL.iter().all(|h| !v.lit(*h)), "nothing is lit without the feed");
        assert_eq!((v.pressure(), v.hovering()), (None, None));
        assert_eq!(v.top_link(), Some((true, "Top button: connected")));

        let stale = view(&crate::service::classify(Ok(Some(include_str!("../fixtures/status-stale.json"))), NOW), &off(), &m);
        assert!(!stale.running && !stale.current());
        assert!(stale.mode_line().starts_with("Last known mode: "));
        assert_eq!(stale.top_link(), None, "a stale file says nothing about now");

        let none = view(&Service::Missing, &feed(Feed::Connecting, None), &m);
        assert_eq!((none.mode.clone(), none.last_top), (None, None));
        assert_eq!(none.mode_line(), "Mode unknown");
        assert_eq!(none.last_top_line(), None);
        assert!(none.feed_problem.is_some());

        let asleep = crate::service::classify(Ok(Some(include_str!("../fixtures/status-config-error.json"))), NOW);
        assert_eq!(view(&asleep, &off(), &m).top_link().map(|t| t.0), Some(false));
    }

    #[test]
    fn the_live_feed_wins_over_the_status_file() {
        let m = sample();
        let (home, other) = names(&m);
        let st = healthy().status().unwrap().clone();
        // The status file (written every few seconds) still names one mode; the feed already names the other.
        let feed_mode = if st.mode == home { other.clone() } else { home.clone() };
        let line = PenLive { in_range: true, touching: true, side: true, pressure: 0.6, mode: feed_mode.clone(), last_top: Some("top_hold".into()), top_seq: 3, top_connected: false, ..Default::default() };
        let v = view(&healthy(), &feed(Feed::Live, Some(line.clone())), &m);
        assert!(v.connected);
        assert_eq!(v.mode, Some((feed_mode.clone(), m.display_label(&feed_mode))));
        assert_eq!(v.mode_name(), Some(feed_mode.as_str()));
        assert_eq!(v.last_top, Some(Gesture::Hold));
        assert_eq!((v.lit(Hotspot::Tip), v.lit(Hotspot::Side), v.lit(Hotspot::Eraser), v.lit(Hotspot::Top)), (true, true, false, false));
        assert_eq!(v.pressure(), Some(0.6));
        assert_eq!(v.hovering(), Some(Hotspot::Tip));
        assert_eq!(v.top_link(), Some((false, "Top button: asleep. One click wakes it.")), "the feed knows the link is down although the file says grabbed");
        assert_eq!(v.feed_problem, None);

        let eraser = PenLive { eraser: true, side: false, ..line.clone() };
        let v = view(&healthy(), &feed(Feed::Replay { done: true }, Some(eraser)), &m);
        assert_eq!((v.lit(Hotspot::Tip), v.lit(Hotspot::Eraser), v.lit(Hotspot::Side)), (false, true, false));
        assert_eq!(v.hovering(), Some(Hotspot::Eraser));

        let hover = PenLive { touching: false, pressure: 0.4, top_connected: true, ..line.clone() };
        let v = view(&Service::Missing, &feed(Feed::Live, Some(hover)), &m);
        assert_eq!(v.pressure(), Some(0.0), "no pressure while hovering");
        assert!(!v.lit(Hotspot::Tip) && v.current());
        assert_eq!(v.mode_line(), format!("Mode: {}", m.display_label(&feed_mode)));
        assert_eq!(v.top_link(), Some((true, "Top button: connected")));

        // a line kept from a connection that has since dropped is not the present
        let dropped = view(&healthy(), &feed(Feed::Unavailable("closed".into()), Some(line)), &m);
        assert!(!dropped.connected && dropped.live.is_none());
        assert_eq!(dropped.mode_name(), Some(st.mode.as_str()));
    }

    #[test]
    fn an_unknown_gesture_key_is_not_highlighted() {
        let text = include_str!("../fixtures/status-healthy.json").replace("top_double", "top_triple");
        assert_eq!(view(&crate::service::classify(Ok(Some(&text)), NOW), &off(), &sample()).last_top, None);
    }

    #[test]
    fn the_panel_follows_the_pen_unless_a_mode_is_picked() {
        let m = sample();
        let (home, other) = names(&m);
        assert_eq!(shown_mode(&m, None, None), home);
        assert_eq!(shown_mode(&m, None, Some(&other)), other);
        assert_eq!(shown_mode(&m, Some(&home), Some(&other)), home);
        assert_eq!(shown_mode(&m, Some("gone"), Some(&other)), other, "a picked mode that was deleted is ignored");
        assert_eq!(shown_mode(&m, None, Some("gone")), home);
    }

    #[test]
    fn the_default_config_reads_in_plain_words() {
        let m = sample();
        let (home, other) = names(&m);
        let (home_label, other_label) = (m.display_label(&home), m.display_label(&other));
        assert_eq!(summary(&m, &home, Hotspot::Tip), "Clicks and draws");
        assert_eq!(summary(&m, &home, Hotspot::Eraser), "Erases");
        assert_eq!(summary(&m, &home, Hotspot::Side), format!("Right click \u{00B7} Double: {other_label}"));
        assert_eq!(summary(&m, &home, Hotspot::Top), "Double: Pen panel \u{00B7} Hold: Print");
        assert_eq!(summary(&m, &other, Hotspot::Tip), "Pans, never clicks");
        assert_eq!(summary(&m, &other, Hotspot::Eraser), "Zooms");
        assert_eq!(summary(&m, &other, Hotspot::Side), format!("Held: zoom \u{00B7} Double: {home_label}"));
        assert_eq!(summary(&m, "gone", Hotspot::Tip), "");
        let rules = rules(&m);
        assert_eq!(rules.len(), 2);
        assert!(rules[0].starts_with(&format!("{other_label} never clicks.")));
        assert!(rules[1].contains(&format!("it returns to {home_label}")));
    }

    #[test]
    fn the_picture_labels_say_when_and_what() {
        let mut m = sample();
        let (home, other) = names(&m);
        let (home_label, other_label) = (m.display_label(&home), m.display_label(&other));
        let rows = |m: &EditModel, mode: &str, h| chip_rows(m, mode, h).into_iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join(", ");
        assert_eq!(rows(&m, &home, Hotspot::Tip), "Touch=Click and draw");
        assert_eq!(rows(&m, &home, Hotspot::Side), format!("Hold=Right click, Double={other_label}"));
        assert_eq!(rows(&m, &home, Hotspot::Eraser), "Touch=Erase");
        assert_eq!(rows(&m, &home, Hotspot::Top), "Single=Nothing, Double=Pen panel, Hold=Print");
        assert_eq!(rows(&m, &other, Hotspot::Tip), "Touch=Pan");
        assert_eq!(rows(&m, &other, Hotspot::Side), format!("Hold=Zoom, Double={home_label}"));
        m.draft.modes.get_mut(&other).unwrap().top_hold = None;
        assert!(rows(&m, &other, Hotspot::Top).ends_with(&format!("Hold={home_label}")), "an unbound hold away from home goes home");
        m.draft.modes.get_mut(&other).unwrap().side_drag = DragAction::Passthrough;
        assert!(rows(&m, &other, Hotspot::Side).starts_with("Hold=Nothing"));
        assert!(chip_rows(&m, "gone", Hotspot::Tip).is_empty());
    }

    #[test]
    fn a_gesture_lists_nothing_each_mode_keys_command_and_open() {
        let m = sample();
        let (home, other) = names(&m);
        let modes = m.mode_names();
        let mode = &m.draft.modes[&home];
        let label = |n: &str| m.display_label(n);
        let rows = action_list(Gesture::Single, mode, &modes);
        assert_eq!(rows.len(), 1 + modes.len() + 3);
        assert_eq!(rows[0], Action::Nothing);
        assert_eq!(rows[rows.len() - 3..], [Action::Keys, Action::Run, Action::Open("panel".into())]);
        let titles: Vec<String> = rows.iter().map(|a| a.title(&home, label)).collect();
        assert!(titles.contains(&format!("Switch to {}", m.display_label(&other))));
        assert!(titles.contains(&format!("Switch to {} (this mode)", m.display_label(&home))));
        assert_eq!(titles[titles.len() - 3..], ["Press keys\u{2026}", "Run a command\u{2026}", "Open the pen panel"]);
        assert_eq!(rows.iter().filter_map(Action::field).collect::<Vec<_>>(), [0, 1]);
        // the sample's home mode: top single unbound, top double opens the panel
        let on = |g: Gesture| rows.iter().filter(|a| a.on(g, mode)).cloned().collect::<Vec<_>>();
        assert_eq!(on(Gesture::Single), [Action::Nothing]);
        assert_eq!(on(Gesture::Double), [Action::Open("panel".into())]);
    }

    #[test]
    fn a_hand_edited_goto_or_window_still_gets_a_row() {
        let mut m = Mode::default();
        Gesture::Single.set_goto(&mut m, Some("gone"));
        Gesture::Single.set_open(&mut m, Some("dock"));
        let rows = action_list(Gesture::Single, &m, &["click".to_string()]);
        assert!(rows.contains(&Action::Goto("gone".into())) && rows.contains(&Action::Open("dock".into())));
        assert_eq!(Action::Open("dock".into()).title("click", str::to_string), "Open \u{201C}dock\u{201D}");
        Action::Goto("gone".into()).tap(Gesture::Single, &mut m);
        assert_eq!(Gesture::Single.goto(&m), None, "tapping it clears it");
        assert!(!action_list(Gesture::Single, &m, &["click".to_string()]).contains(&Action::Goto("gone".into())));
    }

    #[test]
    fn rows_toggle_on_their_own_and_nothing_clears_all() {
        let g = Gesture::Hold;
        let mut m = Mode::default();
        Action::Goto("nav".into()).tap(g, &mut m);
        Action::Open("panel".into()).tap(g, &mut m);
        g.set_keys(&mut m, "ctrl+z");
        g.set_run(&mut m, "true");
        assert!([Action::Goto("nav".into()), Action::Open("panel".into()), Action::Keys, Action::Run].iter().all(|a| a.on(g, &m)));
        assert!(!Action::Nothing.on(g, &m));
        // one switch at a time: picking another replaces it, the other actions stay
        Action::Goto("click".into()).tap(g, &mut m);
        assert_eq!(g.goto(&m), Some("click"));
        assert!(!Action::Goto("nav".into()).on(g, &m) && Action::Keys.on(g, &m));
        // an on row turns off, the rest stay
        Action::Keys.tap(g, &mut m);
        assert_eq!((g.keys(&m), g.run(&m), g.open(&m)), (None, Some("true"), Some("panel")));
        Action::Open("panel".into()).tap(g, &mut m);
        assert_eq!(g.open(&m), None);
        // an off text row only opens its field
        Action::Keys.tap(g, &mut m);
        assert_eq!(g.keys(&m), None);
        Action::Nothing.tap(g, &mut m);
        assert_eq!(g.trigger(&m), None);
        assert!(Action::Nothing.on(g, &m));
        Action::Goto("click".into()).tap(g, &mut m);
        Action::Goto("click".into()).tap(g, &mut m);
        assert_eq!(g.trigger(&m), None, "tapping the on switch again turns it off");
    }

    #[test]
    fn summaries_and_rules_follow_edits() {
        let mut m = sample();
        let (home, other) = names(&m);
        let mode = m.draft.modes.get_mut(&other).unwrap();
        mode.tip_drag = DragAction::Passthrough;
        mode.side_drag = DragAction::Scroll;
        (mode.side_double, mode.top_single, mode.top_double, mode.top_hold) = (None, None, None, None);
        assert_eq!(summary(&m, &other, Hotspot::Side), "Held: pan");
        assert_eq!(summary(&m, &other, Hotspot::Top), "No gesture set");
        assert_eq!(rules(&m).len(), 1, "no mode is a full switch any more");
        let mode = m.draft.modes.get_mut(&other).unwrap();
        mode.tip_drag = DragAction::Zoom;
        mode.side_drag = DragAction::Passthrough;
        Gesture::Single.set_keys(mode, "ctrl+z");
        Gesture::Single.set_run(mode, "true");
        Gesture::Single.set_goto(mode, Some(&home));
        Gesture::Hold.set_run(mode, "true");
        assert_eq!(summary(&m, &other, Hotspot::Tip), "Zooms, never clicks");
        assert_eq!(summary(&m, &other, Hotspot::Side), "No drag");
        assert_eq!(summary(&m, &other, Hotspot::Top), "Single: ctrl+z +2 \u{00B7} Hold: Command");
        // a config with one mode has no way-back rule to state
        let mut one = sample();
        one.draft.modes.get_mut(&home).unwrap().side_double = None;
        assert_eq!(one.delete_mode(&other), Ok(()));
        assert!(rules(&one).is_empty());
    }
}
