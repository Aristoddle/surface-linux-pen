//! The edit model: a draft `Config`, the copy on disk, and every operation the mode editor offers.
//! No I/O and no UI here; `store` does the file work and `ui` only renders this.

use facet_core::{Config, ConfigError, DragAction, Mode, Trigger, Tuning};
use std::time::{Duration, Instant};

pub const MAX_NAME_LEN: usize = 32;
/// Bounds the app offers for `timeout_s`. facet-core accepts any u64; 0 would leave a mode at once.
pub const TIMEOUT_MIN_S: u64 = 1;
pub const TIMEOUT_MAX_S: u64 = 3600;
pub const TIMEOUT_DEFAULT_S: u64 = 30;

/// The four gestures a mode can bind. Each holds a `Trigger`: any mix of goto, keys, run and open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    SideDouble,
    Single,
    Double,
    Hold,
}

pub const GESTURES: [Gesture; 4] = [Gesture::SideDouble, Gesture::Single, Gesture::Double, Gesture::Hold];
/// The three the pen's top button reports (they need its Bluetooth link).
pub const TOP_GESTURES: [Gesture; 3] = [Gesture::Single, Gesture::Double, Gesture::Hold];

impl Gesture {
    /// The key in `facet.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Gesture::SideDouble => "side_double",
            Gesture::Single => "top_single",
            Gesture::Double => "top_double",
            Gesture::Hold => "top_hold",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Gesture::SideDouble => "Double-click while hovering",
            Gesture::Single => "Single click",
            Gesture::Double => "Double click",
            Gesture::Hold => "Hold",
        }
    }
    /// One word, for tight labels.
    pub fn short(self) -> &'static str {
        match self {
            Gesture::SideDouble => "Double",
            Gesture::Single => "Single",
            Gesture::Double => "Double",
            Gesture::Hold => "Hold",
        }
    }
    /// The gesture a `facet.toml` / `status.json` key names.
    pub fn from_key(key: &str) -> Option<Gesture> {
        GESTURES.into_iter().find(|g| g.key() == key)
    }
    fn slot(self, m: &Mode) -> &Option<Trigger> {
        match self {
            Gesture::SideDouble => &m.side_double,
            Gesture::Single => &m.top_single,
            Gesture::Double => &m.top_double,
            Gesture::Hold => &m.top_hold,
        }
    }
    fn slot_mut(self, m: &mut Mode) -> &mut Option<Trigger> {
        match self {
            Gesture::SideDouble => &mut m.side_double,
            Gesture::Single => &mut m.top_single,
            Gesture::Double => &mut m.top_double,
            Gesture::Hold => &mut m.top_hold,
        }
    }
    pub fn trigger(self, m: &Mode) -> Option<&Trigger> {
        self.slot(m).as_ref()
    }
    /// The mode this gesture switches to, if any.
    pub fn goto(self, m: &Mode) -> Option<&str> {
        self.trigger(m).and_then(|t| t.goto.as_deref())
    }
    pub fn keys(self, m: &Mode) -> Option<&str> {
        self.trigger(m).and_then(|t| t.keys.as_deref())
    }
    pub fn run(self, m: &Mode) -> Option<&str> {
        self.trigger(m).and_then(|t| t.run.as_deref())
    }
    pub fn open(self, m: &Mode) -> Option<&str> {
        self.trigger(m).and_then(|t| t.open.as_deref())
    }
    /// Change one gesture's trigger. A field left blank is removed, and a trigger with nothing in it removes the
    /// key from the file, so "bound to nothing" has exactly one spelling.
    fn edit(self, m: &mut Mode, change: impl FnOnce(&mut Trigger)) {
        let slot = self.slot_mut(m);
        let mut t = slot.take().unwrap_or_default();
        change(&mut t);
        for field in [&mut t.goto, &mut t.keys, &mut t.open, &mut t.run] {
            if field.as_deref().is_some_and(|s| s.trim().is_empty()) {
                *field = None;
            }
        }
        *slot = (t != Trigger::default()).then_some(t);
    }
    /// `None` removes the action; the gesture's other actions stay.
    pub fn set_goto(self, m: &mut Mode, target: Option<&str>) {
        self.edit(m, |t| t.goto = target.map(str::to_string));
    }
    /// The text is stored as typed, so a half-typed chord lives in the draft and is not written until it is a chord.
    pub fn set_keys(self, m: &mut Mode, chord: &str) {
        self.edit(m, |t| t.keys = Some(chord.to_string()));
    }
    pub fn set_run(self, m: &mut Mode, command: &str) {
        self.edit(m, |t| t.run = Some(command.to_string()));
    }
    pub fn set_open(self, m: &mut Mode, window: Option<&str>) {
        self.edit(m, |t| t.open = window.map(str::to_string));
    }
}

/// Chords offered as one-tap presets. Every one must parse (tested).
pub const KEY_PRESETS: [&str; 6] = ["Print", "ctrl+z", "ctrl+shift+z", "ctrl+shift+s", "ctrl+c", "ctrl+v"];

/// Windows `open` can name: (value in the file, name shown). facet-session knows only the pen panel today.
pub const OPEN_TARGETS: [(&str, &str); 1] = [("panel", "Pen panel")];

/// Why a chord cannot be saved, in the words of `facet_core::keys::parse_chord`. None: it is a chord.
pub fn keys_problem(chord: &str) -> Option<String> {
    let part = facet_core::keys::parse_chord(chord).err()?;
    Some(if part == chord && chord.contains('+') {
        "A chord is at most 6 keys joined with +.".to_string()
    } else if part.is_empty() {
        "A key is missing next to a +.".to_string()
    } else {
        format!("\u{201C}{part}\u{201D} is not a key. Examples: ctrl+shift+s, Print, super+F5.")
    })
}

/// What a gesture does, in one line, for lists and summaries. `label` turns a mode name into its label.
pub fn describe(t: Option<&Trigger>, label: impl Fn(&str) -> String) -> String {
    let Some(t) = t else { return "Nothing".to_string() };
    let mut parts = vec![];
    if let Some(k) = &t.keys {
        parts.push(format!("presses {k}"));
    }
    if let Some(r) = &t.run {
        parts.push(format!("runs {r}"));
    }
    if let Some(o) = &t.open {
        let name = OPEN_TARGETS.iter().find(|(v, _)| v == o).map(|(_, n)| n.to_lowercase()).unwrap_or_else(|| o.clone());
        parts.push(format!("opens the {name}"));
    }
    if let Some(g) = &t.goto {
        parts.push(format!("switches to {}", label(g)));
    }
    if parts.is_empty() {
        return "Nothing".to_string();
    }
    let s = parts.join(", ");
    format!("{}{}", s[..1].to_uppercase(), &s[1..])
}

/// A mode whose tip does not click: the engine then swallows side taps too (a full switch, like a hand tool).
pub fn never_clicks(m: &Mode) -> bool {
    m.tip_drag != DragAction::Passthrough
}

/// The app keeps floor and ceiling this far apart. facet-core wants 0.05; a little more keeps a pair such as
/// 0.30 / 0.35, which is just under 0.05 in floating point, from being offered.
pub const PRESSURE_MIN_SPAN: f64 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressureEnd {
    Floor,
    Ceiling,
}

/// After the user moved one end of the pressure range: keep both inside 0..1 and `PRESSURE_MIN_SPAN` apart by
/// stopping the end that moved (the other one stays where the user left it).
pub fn settle_pressure(t: &mut Tuning, moved: PressureEnd) {
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    match moved {
        PressureEnd::Floor => t.pressure_floor = r2(t.pressure_floor.clamp(0.0, t.pressure_ceiling - PRESSURE_MIN_SPAN)),
        PressureEnd::Ceiling => t.pressure_ceiling = r2(t.pressure_ceiling.clamp(t.pressure_floor + PRESSURE_MIN_SPAN, 1.0)),
    }
}

/// The tip-feel curve for the preview: `points` samples of (raw pressure, pressure apps receive), both 0..=1,
/// computed by the same `Tuning::map_pressure` the service runs.
pub fn pressure_curve(t: &Tuning, points: usize) -> Vec<[f32; 2]> {
    const MAX: i32 = 4096;
    let n = points.max(2);
    (0..n)
        .map(|i| {
            let raw = (i as f64 / (n - 1) as f64 * MAX as f64).round() as i32;
            // map_pressure never reports less than 1 while touching; the picture calls that 0.
            let out = t.map_pressure(raw, MAX);
            [raw as f32 / MAX as f32, if out <= 1 { 0.0 } else { out as f32 / MAX as f32 }]
        })
        .collect()
}

/// One `goto` that points at a mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub mode: String,
    pub gesture: Gesture,
}

impl std::fmt::Display for Reference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[modes.{}] {}", self.mode, self.gesture.key())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooLong,
    BadChar(char),
    Taken,
    NoSuchMode,
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NameError::Empty => write!(f, "A mode needs a name."),
            NameError::TooLong => write!(f, "Mode names are at most {MAX_NAME_LEN} characters."),
            NameError::BadChar(c) => write!(f, "\"{c}\" is not allowed. Use lowercase letters, digits, - and _."),
            NameError::Taken => write!(f, "Another mode already has that name."),
            NameError::NoSuchMode => write!(f, "That mode no longer exists."),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteBlocked {
    /// The default mode cannot be deleted; make another mode the default first.
    IsDefault,
    /// Other modes switch to this one. Fix or clear these first.
    Referenced(Vec<Reference>),
    NoSuchMode,
}

/// Names are TOML table keys and show up in status.json and the HUD: keep them plain.
pub fn check_name(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(NameError::TooLong);
    }
    match name.chars().find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-' || *c == '_')) {
        Some(c) => Err(NameError::BadChar(c)),
        None => Ok(()),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditModel {
    pub draft: Config,
    /// What is on disk, when the file exists and is valid. None: no file yet, or a file that does not parse.
    saved: Option<Config>,
    /// The draft as the app started: what "Undo changes" goes back to.
    start: Config,
}

impl EditModel {
    /// `on_disk`: the parsed file, or None when it is missing or invalid (the draft then starts from the defaults).
    pub fn new(on_disk: Option<Config>) -> EditModel {
        let draft = on_disk.clone().unwrap_or_default();
        EditModel { start: draft.clone(), draft, saved: on_disk }
    }

    pub fn saved(&self) -> Option<&Config> {
        self.saved.as_ref()
    }

    /// True when "Undo changes" would change the draft or the file. A missing or invalid file the app has not
    /// written yet counts as unchanged.
    pub fn can_undo(&self) -> bool {
        self.draft != self.start || self.saved.as_ref().is_some_and(|s| *s != self.start)
    }

    /// Back to the config the app started with. The caller writes it.
    pub fn undo(&mut self) {
        self.draft = self.start.clone();
    }

    /// True when writing would change the file (including "there is no valid file yet").
    pub fn is_dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.draft)
    }

    /// The draft as the file would hold it, through the same `Config::parse` the service runs on reload.
    pub fn validation(&self) -> Result<(), ConfigError> {
        Config::parse(&self.draft.to_toml()).map(|_| ())
    }

    /// Tests only: the app decides writes with `should_write`.
    #[cfg(test)]
    pub fn can_save(&self) -> bool {
        self.is_dirty() && self.validation().is_ok()
    }

    /// Throw the draft away: back to the file on disk, or to the defaults when there is no valid file.
    /// Used to follow the file when someone else changes it.
    pub fn revert(&mut self) {
        self.draft = self.saved.clone().unwrap_or_default();
    }

    /// True when the draft differs from Facet's built-in settings (so "Restore defaults" would change it).
    pub fn can_restore_defaults(&self) -> bool {
        self.draft != Config::default()
    }

    /// Every setting back to Facet's built-in defaults: modes, bindings and tuning. The caller writes it.
    /// "Undo changes" still goes back to the config the app started with.
    pub fn restore_defaults(&mut self) {
        self.draft = Config::default();
    }

    /// True when the draft holds edits the file does not (so `revert` would drop them).
    pub fn can_revert(&self) -> bool {
        self.draft != self.saved.clone().unwrap_or_default()
    }

    /// Call after a save or when the file changed: `cfg` is what the file now holds (None: missing or invalid).
    /// The draft is left alone.
    pub fn set_on_disk(&mut self, cfg: Option<Config>) {
        self.saved = cfg;
    }

    pub fn is_default(&self, name: &str) -> bool {
        self.draft.default_mode == name
    }

    pub fn mode_names(&self) -> Vec<String> {
        self.draft.modes.keys().cloned().collect()
    }

    /// Label for lists: the mode's label when set, else its name.
    pub fn display_label(&self, name: &str) -> String {
        self.draft.modes.get(name).and_then(|m| m.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| name.to_string())
    }

    /// Adds an empty mode under a free name and returns the name.
    pub fn add_mode(&mut self) -> String {
        let name = (1u32..)
            .map(|i| if i == 1 { "mode".to_string() } else { format!("mode-{i}") })
            .find(|n| !self.draft.modes.contains_key(n))
            .expect("a free name exists");
        self.draft.modes.insert(name.clone(), Mode::default());
        name
    }

    /// Renames a mode and rewrites everything that names it: `default_mode` and every `goto`.
    pub fn rename_mode(&mut self, old: &str, new: &str) -> Result<(), NameError> {
        if old == new {
            return Ok(());
        }
        check_name(new)?;
        if self.draft.modes.contains_key(new) {
            return Err(NameError::Taken);
        }
        let mode = self.draft.modes.remove(old).ok_or(NameError::NoSuchMode)?;
        self.draft.modes.insert(new.to_string(), mode);
        if self.draft.default_mode == old {
            self.draft.default_mode = new.to_string();
        }
        for m in self.draft.modes.values_mut() {
            for g in GESTURES {
                if g.goto(m) == Some(old) {
                    g.set_goto(m, Some(new));
                }
            }
        }
        Ok(())
    }

    /// Every `goto` in OTHER modes that points at `name`. A mode's goto to itself goes away with the mode.
    pub fn references_to(&self, name: &str) -> Vec<Reference> {
        let mut refs = vec![];
        for (mode_name, m) in &self.draft.modes {
            if mode_name == name {
                continue;
            }
            for g in GESTURES {
                if g.goto(m) == Some(name) {
                    refs.push(Reference { mode: mode_name.clone(), gesture: g });
                }
            }
        }
        refs
    }

    pub fn delete_blocked(&self, name: &str) -> Option<DeleteBlocked> {
        if !self.draft.modes.contains_key(name) {
            return Some(DeleteBlocked::NoSuchMode);
        }
        if self.is_default(name) {
            return Some(DeleteBlocked::IsDefault);
        }
        let refs = self.references_to(name);
        (!refs.is_empty()).then_some(DeleteBlocked::Referenced(refs))
    }

    /// Refuses the default mode and any mode another mode still switches to.
    pub fn delete_mode(&mut self, name: &str) -> Result<(), DeleteBlocked> {
        if let Some(blocked) = self.delete_blocked(name) {
            return Err(blocked);
        }
        self.draft.modes.remove(name);
        Ok(())
    }

    /// The explicit fix for `DeleteBlocked::Referenced`: those gestures stop switching mode (their keys, run and
    /// open actions stay). Returns how many were cleared.
    pub fn clear_references(&mut self, name: &str) -> usize {
        let refs = self.references_to(name);
        for r in &refs {
            if let Some(m) = self.draft.modes.get_mut(&r.mode) {
                r.gesture.set_goto(m, None);
            }
        }
        refs.len()
    }

    pub fn set_default(&mut self, name: &str) -> bool {
        let ok = self.draft.modes.contains_key(name);
        if ok {
            self.draft.default_mode = name.to_string();
        }
        ok
    }
}

// ---------- applying changes ----------

/// How long the draft must stay unchanged before it is written, so a half-typed chord or a slider being dragged is
/// not written on every frame.
pub const QUIET: Duration = Duration::from_millis(600);

/// Write the draft now? `since_edit`: time since the user last changed it (None: not changed since the app started
/// or since the draft followed the file). `failed`: the last write for this edit failed; it is tried again only
/// after another edit.
pub fn should_write(dirty: bool, valid: bool, since_edit: Option<Duration>, failed: bool) -> bool {
    dirty && valid && !failed && since_edit.is_some_and(|d| d >= QUIET)
}

/// What the status line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveState {
    /// The file holds the draft.
    Saved,
    /// A change waits for the quiet period, then is written.
    Saving,
    /// Nothing will be written until something changes. `error`: the draft is invalid or the write failed (as
    /// opposed to "nothing changed yet").
    NotSaved { reason: String, error: bool },
}

/// Tracks when the draft last changed and how the last write went. The draft is edited in place by the UI, so an
/// edit is noticed by comparing it with the copy seen last frame.
#[derive(Debug, Clone)]
pub struct AutoSave {
    seen: Config,
    edited_at: Option<Instant>,
    failed: Option<String>,
}

impl AutoSave {
    pub fn new(draft: &Config) -> AutoSave {
        AutoSave { seen: draft.clone(), edited_at: None, failed: None }
    }

    /// Call once a frame. A draft unlike the last one seen is a new edit: the quiet period restarts and a failed
    /// write may be tried again. Returns true on a new edit.
    pub fn observe(&mut self, draft: &Config, now: Instant) -> bool {
        if *draft == self.seen {
            return false;
        }
        self.seen = draft.clone();
        self.edited_at = Some(now);
        self.failed = None;
        true
    }

    /// The draft was replaced by the app itself (following the file on disk, or Undo): not an edit to write.
    pub fn sync(&mut self, draft: &Config) {
        self.seen = draft.clone();
        self.edited_at = None;
        self.failed = None;
    }

    pub fn due(&self, model: &EditModel, now: Instant) -> bool {
        should_write(model.is_dirty(), model.validation().is_ok(), self.edited_at.map(|t| now.saturating_duration_since(t)), self.failed.is_some())
    }

    /// How long until a pending write is due, for scheduling the next frame. None: nothing is waiting.
    pub fn wait(&self, model: &EditModel, now: Instant) -> Option<Duration> {
        let t = self.edited_at?;
        (model.is_dirty() && self.failed.is_none() && model.validation().is_ok()).then(|| QUIET.saturating_sub(now.saturating_duration_since(t)))
    }

    /// The outcome of a write. Err holds the reason, worded to follow "Not saved: ".
    pub fn wrote(&mut self, result: Result<(), String>) {
        self.failed = result.err();
    }

    /// `load_problem`: why the file on disk did not load, on one line (None: it loaded or is missing).
    pub fn state(&self, model: &EditModel, load_problem: Option<&str>) -> SaveState {
        let not_saved = |reason: String, error| SaveState::NotSaved { reason, error };
        if let Some(e) = &self.failed {
            return not_saved(e.clone(), true);
        }
        if let Err(e) = model.validation() {
            return not_saved(e.to_string(), true);
        }
        if !model.is_dirty() {
            return SaveState::Saved;
        }
        if self.edited_at.is_some() {
            return SaveState::Saving;
        }
        let reason = match (model.saved(), load_problem) {
            (None, Some(p)) => format!("facet.toml is not valid ({p}). Showing the defaults. The first change replaces it and keeps a copy as facet.toml.invalid.bak."),
            (None, None) => "there is no config file yet. The first change creates it.".to_string(),
            (Some(_), _) => "the file on disk differs. The next change writes over it.".to_string(),
        };
        not_saved(reason, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use facet_core::DragAction;

    /// The sample fixture is the service's built-in default (asserted below), so mode names come from it.
    fn sample() -> EditModel {
        EditModel::new(Some(Config::parse(include_str!("../fixtures/facet-sample.toml")).expect("fixture parses")))
    }

    /// (default mode, the other mode) of the sample.
    fn names(m: &EditModel) -> (String, String) {
        let home = m.draft.default_mode.clone();
        let other = m.mode_names().into_iter().find(|n| *n != home).expect("the sample has a second mode");
        (home, other)
    }

    #[test]
    fn the_sample_fixture_is_the_built_in_default_config() {
        assert_eq!(sample().draft, Config::default(), "refresh fixtures/facet-sample.toml from facet_core DEFAULT_TOML");
        assert_eq!(include_str!("../fixtures/facet-sample.toml").trim(), facet_core::config::DEFAULT_TOML.trim());
    }

    #[test]
    fn a_loaded_config_is_clean_and_a_missing_one_is_unsaved_defaults() {
        let m = sample();
        assert!(!m.is_dirty());
        assert!(!m.can_save(), "nothing to save");
        let mut fresh = EditModel::new(None);
        assert_eq!(fresh.draft, Config::default());
        assert!(fresh.is_dirty(), "no file on disk yet");
        assert!(fresh.can_save());
        assert!(!fresh.can_revert(), "the draft already is the defaults");
        fresh.set_on_disk(Some(Config::default()));
        assert!(!fresh.is_dirty(), "after the save the draft matches the file");
    }

    #[test]
    fn restore_defaults_resets_everything_and_undo_brings_the_start_back() {
        let mut m = sample();
        let (_, other) = names(&m);
        m.draft.tuning.scroll_mm_per_detent = 6.0;
        m.draft.modes.get_mut(&other).unwrap().tip_drag = DragAction::Zoom;
        m.add_mode();
        let edited = m.draft.clone();
        m = EditModel::new(Some(edited.clone()));
        assert!(m.can_restore_defaults());
        m.restore_defaults();
        assert_eq!(m.draft, Config::default());
        assert!(!m.can_restore_defaults());
        assert!(m.is_dirty(), "the file still holds the edited config until the app writes");
        assert!(m.validation().is_ok());
        assert!(m.can_undo());
        m.undo();
        assert_eq!(m.draft, edited, "Undo changes returns to the config the app started with");
    }

    #[test]
    fn edits_make_it_dirty_and_revert_restores_the_file() {
        let mut m = sample();
        let (_, other) = names(&m);
        let before = m.draft.modes[&other].clone();
        m.draft.tuning.scroll_mm_per_detent = 6.0;
        let mode = m.draft.modes.get_mut(&other).unwrap();
        mode.side_drag = DragAction::Passthrough;
        mode.tip_drag = DragAction::Zoom;
        mode.eraser_drag = DragAction::Scroll;
        assert!(m.is_dirty() && m.can_revert());
        assert!(m.validation().is_ok());
        m.revert();
        assert!(!m.is_dirty());
        assert_eq!(m.draft.modes[&other], before);
        // editing back by hand is also clean
        m.draft.tuning.zoom_mm_per_detent = 9.0;
        m.draft.tuning.zoom_mm_per_detent = 8.0;
        assert!(!m.is_dirty());
    }

    #[test]
    fn invalid_drafts_cannot_be_saved() {
        let mut m = sample();
        let (home, other) = names(&m);
        m.draft.tuning.scroll_mm_per_detent = 0.0;
        assert!(matches!(m.validation(), Err(ConfigError::BadTuning(_))));
        assert!(m.is_dirty() && !m.can_save());
        m.revert();
        // a goto to a mode that is not there (only reachable by hand-editing the draft) also blocks save
        Gesture::Single.set_goto(m.draft.modes.get_mut(&other).unwrap(), Some("nowhere"));
        assert!(matches!(m.validation(), Err(ConfigError::UnknownGoto { .. })));
        assert!(!m.can_save());
        m.revert();
        // a half-typed chord lives in the draft and blocks save; the error names the mode, the gesture and the part
        Gesture::Hold.set_keys(m.draft.modes.get_mut(&home).unwrap(), "ctrl+shft+s");
        match m.validation() {
            Err(ConfigError::BadKeys { mode, gesture, part }) => {
                assert_eq!((mode, gesture, part.as_str()), (home.clone(), Gesture::Hold.key(), "shft"));
            }
            other => panic!("expected BadKeys, got {other:?}"),
        }
        assert!(!m.can_save());
        Gesture::Hold.set_keys(m.draft.modes.get_mut(&home).unwrap(), "ctrl+shift+s");
        assert!(m.can_save());
        // pressure bounds facet-core refuses
        m.draft.tuning.pressure_ceiling = m.draft.tuning.pressure_floor + 0.01;
        assert!(matches!(m.validation(), Err(ConfigError::BadTuning(_))));
        m.revert();
        m.draft.tuning.pressure_gamma = 9.0;
        assert!(matches!(m.validation(), Err(ConfigError::BadTuning(_))));
    }

    #[test]
    fn a_trigger_holds_any_mix_of_actions_and_blank_ones_leave_the_file() {
        let mut m = sample();
        let (home, other) = names(&m);
        let mode = m.draft.modes.get_mut(&home).unwrap();
        let g = Gesture::Single;
        assert_eq!(g.trigger(mode), None, "top_single is free in the default config");
        g.set_keys(mode, "ctrl+z");
        g.set_run(mode, "flatpak run com.example.Notes");
        g.set_open(mode, Some("panel"));
        g.set_goto(mode, Some(&other));
        assert_eq!((g.keys(mode), g.run(mode), g.open(mode), g.goto(mode)), (Some("ctrl+z"), Some("flatpak run com.example.Notes"), Some("panel"), Some(other.as_str())));
        assert!(m.validation().is_ok());
        let text = m.draft.to_toml();
        assert_eq!(Config::parse(&text).unwrap(), m.draft, "all four actions survive the file format");
        // removing actions one at a time keeps the others; the last one removes the key
        let mode = m.draft.modes.get_mut(&home).unwrap();
        g.set_keys(mode, "");
        g.set_run(mode, "   ");
        assert_eq!((g.keys(mode), g.run(mode), g.open(mode)), (None, None, Some("panel")));
        g.set_open(mode, None);
        assert_eq!(g.trigger(mode).map(|t| t.goto.is_some()), Some(true));
        g.set_goto(mode, None);
        assert_eq!(mode.top_single, None);
        assert!(!m.draft.to_toml().contains("top_single"));
        // every gesture has its own slot
        let mode = m.draft.modes.get_mut(&home).unwrap();
        *mode = Mode::default();
        for g in GESTURES {
            g.set_keys(mode, "Print");
        }
        assert!(mode.side_double.is_some() && mode.top_single.is_some() && mode.top_double.is_some() && mode.top_hold.is_some());
        Gesture::SideDouble.set_keys(mode, "");
        assert_eq!(mode.side_double, None);
        assert!(mode.top_hold.is_some());
    }

    #[test]
    fn key_chords_are_judged_by_facet_core_and_presets_all_parse() {
        for p in KEY_PRESETS {
            assert_eq!(keys_problem(p), None, "{p}");
            assert!(facet_core::keys::parse_chord(p).is_ok());
        }
        assert_eq!(keys_problem("super+F5"), None);
        assert!(keys_problem("ctrl+shft+s").unwrap().contains("shft"));
        assert!(keys_problem("ctrl+").unwrap().contains("missing"));
        assert!(keys_problem("a+b+c+d+e+f+g").unwrap().contains("at most 6"));
        assert!(keys_problem("PrintScrn").unwrap().contains("PrintScrn"));
        // whatever keys_problem accepts, Config::parse accepts, and the reverse
        for chord in ["Print", "ctrl+shft+s", "ctrl+", "F25", "f24", " ctrl + s "] {
            let mut m = sample();
            let (home, _) = names(&m);
            Gesture::Hold.set_keys(m.draft.modes.get_mut(&home).unwrap(), chord);
            assert_eq!(keys_problem(chord).is_none(), m.validation().is_ok(), "{chord}");
        }
        for (value, _) in OPEN_TARGETS {
            assert!(!value.is_empty());
        }
    }

    #[test]
    fn describe_says_what_a_gesture_does() {
        let m = sample();
        let (home, other) = names(&m);
        let label = |n: &str| m.display_label(n);
        let mode = &m.draft.modes[&home];
        assert_eq!(describe(Gesture::Single.trigger(mode), label), "Nothing");
        assert_eq!(describe(Gesture::SideDouble.trigger(mode), label), format!("Switches to {}", m.display_label(&other)));
        assert_eq!(describe(Gesture::Double.trigger(mode), label), "Opens the pen panel");
        assert_eq!(describe(Gesture::Hold.trigger(mode), label), "Presses Print");
        let all = Trigger { goto: Some(other.clone()), keys: Some("ctrl+s".into()), open: Some("panel".into()), run: Some("true".into()) };
        assert_eq!(describe(Some(&all), label), format!("Presses ctrl+s, runs true, opens the pen panel, switches to {}", m.display_label(&other)));
        assert_eq!(describe(Some(&Trigger::default()), label), "Nothing");
    }

    #[test]
    fn the_default_config_has_one_mode_that_never_clicks() {
        let m = sample();
        let (home, other) = names(&m);
        assert!(!never_clicks(&m.draft.modes[&home]));
        assert!(never_clicks(&m.draft.modes[&other]));
    }

    #[test]
    fn the_pressure_curve_is_map_pressure_and_the_ends_stay_apart() {
        let t = Tuning::default();
        let c = pressure_curve(&t, 101);
        assert_eq!(c.len(), 101);
        assert_eq!(c[0], [0.0, 0.0]);
        assert_eq!(c[100], [1.0, 1.0]);
        assert!(c.windows(2).all(|w| w[1][1] >= w[0][1] && w[1][0] > w[0][0]), "monotonic");
        let at = |x: f32| c.iter().find(|p| (p[0] - x).abs() < 0.001).unwrap()[1];
        assert_eq!(at(0.16), 0.0, "the floor maps to nothing");
        assert_eq!(at(0.80), 1.0, "the ceiling is full pressure");
        assert!((at(0.48) - 0.5).abs() < 0.01, "linear in between at gamma 1");
        let soft = Tuning { pressure_gamma: 0.5, ..Tuning::default() };
        let firm = Tuning { pressure_gamma: 2.0, ..Tuning::default() };
        let mid = |t: &Tuning| pressure_curve(t, 101)[48][1];
        assert!(mid(&soft) > mid(&t) && mid(&t) > mid(&firm));
        assert_eq!(pressure_curve(&t, 0).len(), 2);

        let mut t = Tuning::default();
        t.pressure_floor = 0.95;
        settle_pressure(&mut t, PressureEnd::Floor);
        assert_eq!(t.pressure_floor, 0.74);
        t.pressure_ceiling = 0.1;
        settle_pressure(&mut t, PressureEnd::Ceiling);
        assert_eq!(t.pressure_ceiling, 0.80);
        // every pair the app can produce is one facet-core accepts
        for f in 0..=94 {
            let mut t = Tuning { pressure_floor: f as f64 / 100.0, pressure_ceiling: 0.0, ..Tuning::default() };
            settle_pressure(&mut t, PressureEnd::Ceiling);
            let cfg = Config { tuning: t, ..Config::default() };
            assert!(cfg.validate().is_ok(), "floor {f}");
        }
    }

    #[test]
    fn add_mode_picks_a_free_name_and_stays_valid() {
        let mut m = sample();
        assert_eq!(m.add_mode(), "mode");
        assert_eq!(m.add_mode(), "mode-2");
        assert_eq!(m.draft.modes["mode"], Mode::default());
        assert!(m.validation().is_ok());
        assert!(m.can_save());
    }

    #[test]
    fn rename_rewrites_default_mode_and_every_goto_and_keeps_other_actions() {
        let mut m = sample();
        let (home, other) = names(&m);
        // a gesture that both presses a key and switches to the default mode
        let g = Gesture::Hold;
        g.set_goto(m.draft.modes.get_mut(&other).unwrap(), Some(&home));
        let keys_before = g.keys(&m.draft.modes[&other]).map(str::to_string);
        assert!(keys_before.is_some(), "the sample binds top_hold to a key");
        m.rename_mode(&home, "draw").unwrap();
        assert_eq!(m.draft.default_mode, "draw");
        assert!(!m.draft.modes.contains_key(&home));
        assert_eq!(Gesture::SideDouble.goto(&m.draft.modes[&other]), Some("draw"));
        assert_eq!(g.goto(&m.draft.modes[&other]), Some("draw"));
        assert_eq!(g.keys(&m.draft.modes[&other]).map(str::to_string), keys_before);
        assert!(m.validation().is_ok(), "no dangling goto after a rename");
        // and the result survives the file format
        assert_eq!(Config::parse(&m.draft.to_toml()).unwrap(), m.draft);
    }

    #[test]
    fn rename_rejects_bad_and_taken_names_without_changing_anything() {
        let mut m = sample();
        let (home, other) = names(&m);
        let before = m.draft.clone();
        assert_eq!(m.rename_mode(&other, &home), Err(NameError::Taken));
        assert_eq!(m.rename_mode(&other, ""), Err(NameError::Empty));
        assert_eq!(m.rename_mode(&other, "Zoom"), Err(NameError::BadChar('Z')));
        assert_eq!(m.rename_mode(&other, "zoom in"), Err(NameError::BadChar(' ')));
        assert_eq!(m.rename_mode(&other, &"z".repeat(33)), Err(NameError::TooLong));
        assert_eq!(m.rename_mode("gone", "here"), Err(NameError::NoSuchMode));
        assert_eq!(m.rename_mode(&other, &other), Ok(()));
        assert_eq!(m.draft, before);
    }

    #[test]
    fn the_default_mode_cannot_be_deleted() {
        let mut m = sample();
        let (home, _) = names(&m);
        assert_eq!(m.delete_mode(&home), Err(DeleteBlocked::IsDefault));
        assert!(m.draft.modes.contains_key(&home));
        // even with no references at all
        m.clear_references(&home);
        assert_eq!(m.delete_mode(&home), Err(DeleteBlocked::IsDefault));
    }

    #[test]
    fn a_goto_target_cannot_be_deleted_until_the_reference_is_fixed() {
        let mut m = sample();
        let (home, other) = names(&m);
        let third = m.add_mode();
        let blocked = m.delete_mode(&other).unwrap_err();
        assert_eq!(blocked, DeleteBlocked::Referenced(vec![Reference { mode: home.clone(), gesture: Gesture::SideDouble }]));
        assert!(m.draft.modes.contains_key(&other));
        // fix 1: point the reference somewhere else
        Gesture::SideDouble.set_goto(m.draft.modes.get_mut(&home).unwrap(), Some(&third));
        assert_eq!(m.delete_mode(&other), Ok(()));
        assert!(m.validation().is_ok());
        // fix 2: clear the references; the gesture's other actions stay
        Gesture::Hold.set_goto(m.draft.modes.get_mut(&home).unwrap(), Some(&third));
        assert!(matches!(m.delete_mode(&third), Err(DeleteBlocked::Referenced(r)) if r.len() == 2));
        assert_eq!(m.clear_references(&third), 2);
        assert_eq!(m.draft.modes[&home].side_double, None, "a gesture that only switched mode is now unbound");
        assert!(Gesture::Hold.keys(&m.draft.modes[&home]).is_some(), "top_hold still presses its key");
        assert_eq!(m.delete_mode(&third), Ok(()));
        assert!(m.validation().is_ok());
        assert_eq!(m.mode_names(), vec![home.clone()]);
        assert_eq!(m.delete_mode(&third), Err(DeleteBlocked::NoSuchMode));
    }

    #[test]
    fn a_self_reference_does_not_block_deleting_the_mode() {
        let mut m = sample();
        let name = m.add_mode();
        Gesture::Single.set_goto(m.draft.modes.get_mut(&name).unwrap(), Some(&name));
        assert_eq!(m.delete_mode(&name), Ok(()));
    }

    #[test]
    fn should_write_waits_for_quiet_and_never_writes_an_invalid_or_failed_draft() {
        let ms = Duration::from_millis;
        assert!(should_write(true, true, Some(QUIET), false), "a valid edit is written after the quiet period");
        assert!(should_write(true, true, Some(ms(5000)), false));
        assert!(!should_write(true, true, Some(ms(599)), false), "not while the user may still be typing");
        assert!(!should_write(true, false, Some(ms(60_000)), false), "an invalid draft is never written");
        assert!(!should_write(true, true, Some(ms(60_000)), true), "a failed write is not retried by itself");
        assert!(!should_write(false, true, Some(ms(60_000)), false), "nothing to write");
        assert!(!should_write(true, true, None, false), "no edit yet: opening the app writes nothing");
    }

    #[test]
    fn autosave_writes_a_valid_edit_once_the_draft_is_still() {
        let mut m = sample();
        let t0 = Instant::now();
        let mut a = AutoSave::new(&m.draft);
        assert!(!a.observe(&m.draft, t0));
        assert_eq!(a.state(&m, None), SaveState::Saved);
        m.draft.tuning.scroll_mm_per_detent = 6.0;
        assert!(a.observe(&m.draft, t0));
        assert_eq!(a.state(&m, None), SaveState::Saving);
        assert!(!a.due(&m, t0 + Duration::from_millis(300)));
        assert_eq!(a.wait(&m, t0 + Duration::from_millis(200)), Some(Duration::from_millis(400)));
        // another change restarts the quiet period
        m.draft.tuning.scroll_mm_per_detent = 6.1;
        let t1 = t0 + Duration::from_millis(500);
        assert!(a.observe(&m.draft, t1));
        assert!(!a.due(&m, t0 + QUIET));
        assert!(a.due(&m, t1 + QUIET));
        // written: the file now holds the draft
        a.wrote(Ok(()));
        m.set_on_disk(Some(m.draft.clone()));
        assert!(!a.due(&m, t1 + QUIET * 10));
        assert_eq!(a.state(&m, None), SaveState::Saved);
        assert_eq!(a.wait(&m, t1 + QUIET), None);
    }

    #[test]
    fn autosave_never_writes_an_invalid_draft_and_says_why() {
        let mut m = sample();
        let (home, _) = names(&m);
        let t0 = Instant::now();
        let mut a = AutoSave::new(&m.draft);
        Gesture::Hold.set_keys(m.draft.modes.get_mut(&home).unwrap(), "ctrl+shft");
        a.observe(&m.draft, t0);
        assert!(!a.due(&m, t0 + Duration::from_secs(3600)));
        assert_eq!(a.wait(&m, t0), None);
        match a.state(&m, None) {
            SaveState::NotSaved { reason, error: true } => assert!(reason.contains("shft"), "{reason}"),
            other => panic!("expected NotSaved, got {other:?}"),
        }
        // finishing the chord is an edit like any other
        let t1 = t0 + Duration::from_secs(1);
        Gesture::Hold.set_keys(m.draft.modes.get_mut(&home).unwrap(), "ctrl+shift");
        a.observe(&m.draft, t1);
        assert!(a.due(&m, t1 + QUIET));
    }

    #[test]
    fn a_failed_write_is_reported_and_retried_only_after_another_edit() {
        let mut m = sample();
        let t0 = Instant::now();
        let mut a = AutoSave::new(&m.draft);
        m.draft.tuning.natural_scroll = !m.draft.tuning.natural_scroll;
        a.observe(&m.draft, t0);
        assert!(a.due(&m, t0 + QUIET));
        a.wrote(Err("permission denied".into()));
        assert_eq!(a.state(&m, None), SaveState::NotSaved { reason: "permission denied".into(), error: true });
        assert!(!a.due(&m, t0 + QUIET * 100), "no retry loop");
        assert!(!a.observe(&m.draft, t0 + QUIET * 2), "an unchanged draft is not an edit");
        assert!(!a.due(&m, t0 + QUIET * 100));
        m.draft.tuning.scroll_mm_per_detent = 7.0;
        let t1 = t0 + Duration::from_secs(5);
        a.observe(&m.draft, t1);
        assert_eq!(a.state(&m, None), SaveState::Saving);
        assert!(a.due(&m, t1 + QUIET));
    }

    #[test]
    fn opening_the_app_on_a_missing_or_invalid_file_writes_nothing_until_a_change() {
        let m = EditModel::new(None);
        let mut a = AutoSave::new(&m.draft);
        let t0 = Instant::now();
        a.observe(&m.draft, t0);
        assert!(m.is_dirty(), "there is no valid file");
        assert!(!a.due(&m, t0 + Duration::from_secs(3600)));
        match a.state(&m, None) {
            SaveState::NotSaved { reason, error: false } => assert!(reason.contains("first change creates it"), "{reason}"),
            other => panic!("{other:?}"),
        }
        match a.state(&m, Some("line 4: unknown field")) {
            SaveState::NotSaved { reason, error: false } => assert!(reason.contains("line 4") && reason.contains("facet.toml.invalid.bak"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn following_the_file_is_not_an_edit() {
        let mut m = sample();
        let mut a = AutoSave::new(&m.draft);
        let t0 = Instant::now();
        let mut theirs = m.draft.clone();
        theirs.tuning.zoom_mm_per_detent = 12.0;
        // the order `ui::App::poll` uses: judge our edits against the old file, then take the new one
        assert!(!m.can_revert(), "no edits of ours: follow the file");
        m.set_on_disk(Some(theirs.clone()));
        m.revert();
        assert_eq!(m.draft, theirs);
        a.sync(&m.draft);
        assert!(!a.observe(&m.draft, t0));
        assert!(!a.due(&m, t0 + QUIET * 10));
        assert_eq!(a.state(&m, None), SaveState::Saved);
    }

    #[test]
    fn undo_goes_back_to_the_config_the_app_started_with() {
        let mut m = sample();
        let start = m.draft.clone();
        assert!(!m.can_undo());
        m.draft.tuning.drag_threshold_mm = 4.0;
        assert!(m.can_undo());
        m.set_on_disk(Some(m.draft.clone()));
        m.draft.tuning.drag_threshold_mm = 5.0;
        m.set_on_disk(Some(m.draft.clone()));
        m.undo();
        assert_eq!(m.draft, start);
        assert!(m.can_undo(), "the file still holds the change until Undo writes");
        m.set_on_disk(Some(m.draft.clone()));
        assert!(!m.can_undo());
        // a missing file: nothing to undo until the app writes one, and Undo then writes the defaults
        let mut fresh = EditModel::new(None);
        assert!(!fresh.can_undo());
        fresh.draft.tuning.natural_scroll = false;
        fresh.set_on_disk(Some(fresh.draft.clone()));
        assert!(fresh.can_undo());
        fresh.undo();
        fresh.set_on_disk(Some(fresh.draft.clone()));
        assert_eq!(fresh.draft, Config::default());
        assert!(!fresh.can_undo());
    }

    #[test]
    fn gesture_keys_round_trip() {
        for g in GESTURES {
            assert_eq!(Gesture::from_key(g.key()), Some(g));
        }
        assert_eq!(Gesture::from_key("top_triple"), None);
        assert_eq!(GESTURES.map(Gesture::short), ["Double", "Single", "Double", "Hold"]);
    }

    #[test]
    fn set_default_and_labels() {
        let mut m = sample();
        let (_, other) = names(&m);
        assert!(m.set_default(&other));
        assert!(!m.set_default("nope"));
        assert_eq!(m.draft.default_mode, other);
        assert_eq!(m.delete_blocked(&other), Some(DeleteBlocked::IsDefault));
        let label = m.draft.modes[&other].label.clone().expect("the sample labels its modes");
        assert_eq!(m.display_label(&other), label);
        m.draft.modes.get_mut(&other).unwrap().label = None;
        assert_eq!(m.display_label(&other), other);
    }
}
