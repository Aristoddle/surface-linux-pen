//! The edit model: a draft `Config`, the copy on disk, and every operation the mode editor offers.
//! No I/O and no UI here; `store` does the file work and `ui` only renders this.

use facet_core::{Config, ConfigError, Mode, Trigger};

pub const MAX_NAME_LEN: usize = 32;
/// Bounds the app offers for `timeout_s`. facet-core accepts any u64; 0 would leave a mode at once.
pub const TIMEOUT_MIN_S: u64 = 1;
pub const TIMEOUT_MAX_S: u64 = 3600;
pub const TIMEOUT_DEFAULT_S: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Single,
    Double,
    Hold,
}

pub const GESTURES: [Gesture; 3] = [Gesture::Single, Gesture::Double, Gesture::Hold];

impl Gesture {
    /// The key in `facet.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Gesture::Single => "top_single",
            Gesture::Double => "top_double",
            Gesture::Hold => "top_hold",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Gesture::Single => "Single click",
            Gesture::Double => "Double click",
            Gesture::Hold => "Hold",
        }
    }
    /// One word, for tight labels.
    pub fn short(self) -> &'static str {
        match self {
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
            Gesture::Single => &m.top_single,
            Gesture::Double => &m.top_double,
            Gesture::Hold => &m.top_hold,
        }
    }
    fn slot_mut(self, m: &mut Mode) -> &mut Option<Trigger> {
        match self {
            Gesture::Single => &mut m.top_single,
            Gesture::Double => &mut m.top_double,
            Gesture::Hold => &mut m.top_hold,
        }
    }
    /// The mode this gesture switches to, if any.
    pub fn goto(self, m: &Mode) -> Option<&str> {
        self.slot(m).as_ref().and_then(|t| t.goto.as_deref())
    }
    /// `None` removes the key from the file.
    pub fn set_goto(self, m: &mut Mode, target: Option<&str>) {
        *self.slot_mut(m) = target.map(|t| Trigger { goto: Some(t.to_string()) });
    }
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
}

impl EditModel {
    /// `on_disk`: the parsed file, or None when it is missing or invalid (the draft then starts from the defaults).
    pub fn new(on_disk: Option<Config>) -> EditModel {
        EditModel { draft: on_disk.clone().unwrap_or_default(), saved: on_disk }
    }

    pub fn saved(&self) -> Option<&Config> {
        self.saved.as_ref()
    }

    /// True when Save would change the file (including "there is no valid file yet").
    pub fn is_dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.draft)
    }

    pub fn validation(&self) -> Result<(), ConfigError> {
        self.draft.validate()
    }

    pub fn can_save(&self) -> bool {
        self.is_dirty() && self.validation().is_ok()
    }

    /// Throw the draft away: back to the file on disk, or to the defaults when there is no valid file.
    pub fn revert(&mut self) {
        self.draft = self.saved.clone().unwrap_or_default();
    }

    /// True when Revert would change the draft.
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

    /// The explicit fix for `DeleteBlocked::Referenced`: those gestures then do nothing. Returns how many were cleared.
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

#[cfg(test)]
mod tests {
    use super::*;
    use facet_core::DragAction;

    fn sample() -> EditModel {
        EditModel::new(Some(Config::parse(include_str!("../fixtures/facet-sample.toml")).expect("fixture parses")))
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
    fn edits_make_it_dirty_and_revert_restores_the_file() {
        let mut m = sample();
        m.draft.tuning.scroll_mm_per_detent = 6.0;
        m.draft.modes.get_mut("zoom").unwrap().side_drag = DragAction::Scroll;
        assert!(m.is_dirty() && m.can_revert());
        m.revert();
        assert!(!m.is_dirty());
        assert_eq!(m.draft.modes["zoom"].side_drag, DragAction::Zoom);
        // editing back by hand is also clean
        m.draft.tuning.zoom_mm_per_detent = 9.0;
        m.draft.tuning.zoom_mm_per_detent = 8.0;
        assert!(!m.is_dirty());
    }

    #[test]
    fn invalid_drafts_cannot_be_saved() {
        let mut m = sample();
        m.draft.tuning.scroll_mm_per_detent = 0.0;
        assert!(matches!(m.validation(), Err(ConfigError::BadTuning(_))));
        assert!(m.is_dirty() && !m.can_save());
        m.revert();
        // a goto to a mode that is not there (only reachable by hand-editing the draft) also blocks save
        Gesture::Single.set_goto(m.draft.modes.get_mut("zoom").unwrap(), Some("nowhere"));
        assert!(matches!(m.validation(), Err(ConfigError::UnknownGoto { .. })));
        assert!(!m.can_save());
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
    fn rename_rewrites_default_mode_and_every_goto() {
        let mut m = sample();
        m.rename_mode("ink", "draw").unwrap();
        assert_eq!(m.draft.default_mode, "draw");
        assert!(!m.draft.modes.contains_key("ink"));
        assert_eq!(Gesture::Double.goto(&m.draft.modes["zoom"]), Some("draw"));
        assert_eq!(Gesture::Single.goto(&m.draft.modes["precise"]), Some("draw"));
        assert!(m.validation().is_ok(), "no dangling goto after a rename");
        // and the result survives the file format
        assert_eq!(Config::parse(&m.draft.to_toml()).unwrap(), m.draft);
    }

    #[test]
    fn rename_rejects_bad_and_taken_names_without_changing_anything() {
        let mut m = sample();
        let before = m.draft.clone();
        assert_eq!(m.rename_mode("zoom", "ink"), Err(NameError::Taken));
        assert_eq!(m.rename_mode("zoom", ""), Err(NameError::Empty));
        assert_eq!(m.rename_mode("zoom", "Zoom"), Err(NameError::BadChar('Z')));
        assert_eq!(m.rename_mode("zoom", "zoom in"), Err(NameError::BadChar(' ')));
        assert_eq!(m.rename_mode("zoom", &"z".repeat(33)), Err(NameError::TooLong));
        assert_eq!(m.rename_mode("gone", "here"), Err(NameError::NoSuchMode));
        assert_eq!(m.rename_mode("zoom", "zoom"), Ok(()));
        assert_eq!(m.draft, before);
    }

    #[test]
    fn the_default_mode_cannot_be_deleted() {
        let mut m = sample();
        assert_eq!(m.delete_mode("ink"), Err(DeleteBlocked::IsDefault));
        assert!(m.draft.modes.contains_key("ink"));
        // even with no references at all
        m.clear_references("ink");
        assert_eq!(m.delete_mode("ink"), Err(DeleteBlocked::IsDefault));
    }

    #[test]
    fn a_goto_target_cannot_be_deleted_until_the_reference_is_fixed() {
        let mut m = sample();
        let blocked = m.delete_mode("zoom").unwrap_err();
        assert_eq!(blocked, DeleteBlocked::Referenced(vec![Reference { mode: "ink".into(), gesture: Gesture::Double }]));
        assert!(m.draft.modes.contains_key("zoom"));
        // fix 1: point the reference somewhere else
        Gesture::Double.set_goto(m.draft.modes.get_mut("ink").unwrap(), Some("precise"));
        assert_eq!(m.delete_mode("zoom"), Ok(()));
        assert!(m.validation().is_ok());
        // fix 2: clear the references
        assert!(matches!(m.delete_mode("precise"), Err(DeleteBlocked::Referenced(r)) if r.len() == 2));
        assert_eq!(m.clear_references("precise"), 2);
        assert_eq!(m.delete_mode("precise"), Ok(()));
        assert!(m.validation().is_ok());
        assert_eq!(m.mode_names(), vec!["ink".to_string()]);
        assert_eq!(m.delete_mode("precise"), Err(DeleteBlocked::NoSuchMode));
    }

    #[test]
    fn a_self_reference_does_not_block_deleting_the_mode() {
        let mut m = sample();
        let name = m.add_mode();
        Gesture::Single.set_goto(m.draft.modes.get_mut(&name).unwrap(), Some(&name));
        assert_eq!(m.delete_mode(&name), Ok(()));
    }

    #[test]
    fn gesture_keys_round_trip() {
        for g in GESTURES {
            assert_eq!(Gesture::from_key(g.key()), Some(g));
        }
        assert_eq!(Gesture::from_key("top_triple"), None);
        assert_eq!(GESTURES.map(Gesture::short), ["Single", "Double", "Hold"]);
    }

    #[test]
    fn set_default_and_goto_none_removes_the_key() {
        let mut m = sample();
        assert!(m.set_default("zoom"));
        assert!(!m.set_default("nope"));
        assert_eq!(m.draft.default_mode, "zoom");
        assert_eq!(m.delete_blocked("zoom"), Some(DeleteBlocked::IsDefault));
        Gesture::Double.set_goto(m.draft.modes.get_mut("zoom").unwrap(), None);
        assert_eq!(m.draft.modes["zoom"].top_double, None);
        assert!(!m.draft.to_toml().contains("top_double = { goto = \"ink\" }"));
        assert_eq!(m.display_label("zoom"), "Zoom");
        m.draft.modes.get_mut("zoom").unwrap().label = None;
        assert_eq!(m.display_label("zoom"), "zoom");
    }
}
