//! `facet.toml` on disk. Reads go through `Config::parse`, writes through `Config::to_toml`, and nothing is
//! written unless the exact bytes parse back to the config being saved.

use facet_core::{Config, ConfigError};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Loaded {
    /// No file yet. The app starts from the built-in defaults; the first change creates it.
    Missing,
    Valid(Config),
    /// The file exists but `Config::parse` rejects it.
    Invalid(String),
    /// The file exists but cannot be read.
    Unreadable(String),
}

impl Loaded {
    pub fn config(&self) -> Option<&Config> {
        match self {
            Loaded::Valid(c) => Some(c),
            _ => None,
        }
    }
}

pub fn load(path: &Path) -> Loaded {
    match fs::read_to_string(path) {
        Ok(text) => match Config::parse(&text) {
            Ok(c) => Loaded::Valid(c),
            Err(e) => Loaded::Invalid(e.to_string()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::Missing,
        Err(e) => Loaded::Unreadable(e.to_string()),
    }
}

/// A TOML error spans several lines (position, source excerpt, caret, cause). For a status line keep the
/// position and the cause: the first and the last non-empty line.
pub fn one_line(error: &str) -> String {
    let lines: Vec<&str> = error.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    match (lines.first(), lines.last()) {
        (Some(first), Some(last)) if lines.len() > 1 => format!("{first}: {last}"),
        (Some(only), _) => only.to_string(),
        _ => String::new(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SaveError {
    /// The config does not validate. Nothing was written.
    Invalid(ConfigError),
    /// The serialized text does not parse back to the same config. Nothing was written.
    RoundTrip(String),
    Io(String),
}

/// The reason alone, worded to follow "Not saved: ".
impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Invalid(e) => write!(f, "the config is invalid: {e}"),
            SaveError::RoundTrip(e) => write!(f, "the file would not read back the same: {e}"),
            SaveError::Io(e) => write!(f, "{e}"),
        }
    }
}

/// The exact text a write puts in the file, or the reason nothing may be written.
pub fn render(cfg: &Config) -> Result<String, SaveError> {
    cfg.validate().map_err(SaveError::Invalid)?;
    let text = cfg.to_toml();
    match Config::parse(&text) {
        Ok(back) if &back == cfg => Ok(text),
        Ok(_) => Err(SaveError::RoundTrip("values changed in the round trip".into())),
        Err(e) => Err(SaveError::RoundTrip(e.to_string())),
    }
}

/// Where a file that did not parse is kept when the app replaces it.
pub fn invalid_backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".invalid.bak");
    path.with_file_name(name)
}

/// Atomic save: write a temp file next to the target, fsync it, rename over the target.
/// A reader (facetd reloads on change) sees the old file or the new one, never a partial one.
/// If the file being replaced does not parse (a hand edit gone wrong), it is copied to
/// `<name>.invalid.bak` first, so a write never destroys text the app could not read.
pub fn save_atomic(path: &Path, cfg: &Config) -> Result<(), SaveError> {
    let text = render(cfg)?;
    let io = |e: std::io::Error| SaveError::Io(e.to_string());
    // Write through a symlink instead of replacing the link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&dir).map_err(io)?;
    if let Ok(old) = fs::read_to_string(&target) {
        if Config::parse(&old).is_err() {
            fs::write(invalid_backup_path(&target), old).map_err(io)?;
        }
    }
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(target.file_name().unwrap_or_default());
    tmp_name.push(format!(".tmp-{}", std::process::id()));
    let tmp = dir.join(tmp_name);
    let written = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, &target)?;
        // Make the rename durable. Not every filesystem lets a directory be opened or synced: best effort.
        if let Ok(d) = fs::File::open(&dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(io(e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use facet_core::DragAction;

    const SAMPLE: &str = include_str!("../fixtures/facet-sample.toml");

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("facet-app-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn sample_fixture_loads_and_missing_file_is_missing() {
        let d = scratch("load");
        let p = d.join("facet.toml");
        assert_eq!(load(&p), Loaded::Missing);
        fs::write(&p, SAMPLE).unwrap();
        let cfg = load(&p).config().cloned().expect("fixture is valid");
        assert_eq!(cfg, Config::default(), "the sample is the built-in default");
        fs::write(&p, "version = 1\ndefault_mode = \"ink\"\n[modes.ink]\nside_drga = \"scroll\"\n").unwrap();
        assert!(matches!(load(&p), Loaded::Invalid(_)));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_multi_line_parse_error_is_summarised_on_one_line() {
        let e = Config::parse("version = 1\ndefault_mode = \"ink\"\n[modes.ink]\nside_drga = \"scroll\"\n").unwrap_err().to_string();
        assert!(e.lines().count() > 1);
        let one = one_line(&e);
        assert_eq!(one.lines().count(), 1);
        assert!(one.contains("line 4") && one.contains("unknown field `side_drga`"), "{one}");
        assert_eq!(one_line("plain"), "plain");
        assert_eq!(one_line(""), "");
    }

    #[test]
    fn save_creates_the_directory_and_the_file_reads_back_identical() {
        let d = scratch("create");
        let p = d.join("nested/facet/facet.toml");
        let mut cfg = Config::parse(SAMPLE).unwrap();
        cfg.tuning.scroll_mm_per_detent = 5.5;
        let home = cfg.default_mode.clone();
        cfg.modes.get_mut(&home).unwrap().eraser_drag = DragAction::Zoom;
        cfg.modes.get_mut(&home).unwrap().top_single = Some(facet_core::Trigger { keys: Some("ctrl+shift+s".into()), run: Some("true".into()), ..Default::default() });
        save_atomic(&p, &cfg).unwrap();
        assert_eq!(load(&p), Loaded::Valid(cfg.clone()));
        assert_eq!(fs::read_to_string(&p).unwrap(), cfg.to_toml(), "the file is exactly Config::to_toml");
        assert_eq!(entries(p.parent().unwrap()), vec!["facet.toml"], "no temp file left behind");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_invalid_config_is_never_written() {
        let d = scratch("invalid");
        let p = d.join("facet.toml");
        fs::write(&p, SAMPLE).unwrap();
        let mut cfg = Config::parse(SAMPLE).unwrap();
        let home = cfg.default_mode.clone();
        cfg.modes.get_mut(&home).unwrap().top_double = Some(facet_core::Trigger { goto: Some("zom".into()), ..Default::default() });
        assert!(matches!(save_atomic(&p, &cfg), Err(SaveError::Invalid(ConfigError::UnknownGoto { .. }))));
        cfg = Config::parse(SAMPLE).unwrap();
        cfg.modes.get_mut(&home).unwrap().top_hold = Some(facet_core::Trigger { keys: Some("Prnt".into()), ..Default::default() });
        assert!(matches!(save_atomic(&p, &cfg), Err(SaveError::Invalid(ConfigError::BadKeys { .. }))));
        cfg = Config::parse(SAMPLE).unwrap();
        cfg.tuning.zoom_mm_per_detent = -1.0;
        assert!(matches!(save_atomic(&p, &cfg), Err(SaveError::Invalid(ConfigError::BadTuning(_)))));
        cfg.tuning.zoom_mm_per_detent = f64::NAN;
        assert!(save_atomic(&p, &cfg).is_err());
        cfg = Config::parse(SAMPLE).unwrap();
        cfg.modes.remove(&home);
        assert!(matches!(save_atomic(&p, &cfg), Err(SaveError::Invalid(_))));
        assert_eq!(fs::read_to_string(&p).unwrap(), SAMPLE, "the file on disk is untouched");
        assert_eq!(entries(&d), vec!["facet.toml"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_value_toml_cannot_carry_is_refused_by_the_round_trip() {
        let mut cfg = Config::default();
        cfg.tuning.scroll_mm_per_detent = f64::INFINITY; // passes validate (> 0), must still never reach disk as-is
        match render(&cfg) {
            Ok(text) => assert_eq!(Config::parse(&text).unwrap(), cfg),
            Err(e) => assert!(matches!(e, SaveError::RoundTrip(_))),
        }
    }

    #[test]
    fn saving_over_a_file_that_does_not_parse_keeps_a_copy_of_it() {
        let d = scratch("backup");
        let p = d.join("facet.toml");
        let broken = "version = 1\ndefault_mode = \"ink\"\n# my hand edit\n[modes.ink]\nside_drga = \"scroll\"\n";
        fs::write(&p, broken).unwrap();
        let cfg = Config::default();
        save_atomic(&p, &cfg).unwrap();
        assert_eq!(load(&p), Loaded::Valid(cfg.clone()));
        assert_eq!(fs::read_to_string(invalid_backup_path(&p)).unwrap(), broken);
        // a valid file is replaced without a backup
        fs::remove_file(invalid_backup_path(&p)).unwrap();
        save_atomic(&p, &Config::parse(SAMPLE).unwrap()).unwrap();
        assert_eq!(entries(&d), vec!["facet.toml"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn save_writes_through_a_symlink_and_keeps_the_link() {
        let d = scratch("symlink");
        let real = d.join("real.toml");
        let link = d.join("facet.toml");
        fs::write(&real, SAMPLE).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let cfg = Config::default();
        save_atomic(&link, &cfg).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(load(&real), Loaded::Valid(cfg));
        fs::remove_dir_all(&d).unwrap();
    }

    /// INVARIANT: the app never writes a config `Config::parse` would reject. Drive the autosave path (edit, wait,
    /// write when due) through valid and invalid drafts and re-parse the file after every step.
    #[test]
    fn autosave_only_ever_writes_text_config_parse_accepts() {
        use crate::edit::{AutoSave, EditModel, Gesture, QUIET};
        use std::time::Instant;
        let d = scratch("autosave");
        let p = d.join("facet.toml");
        fs::write(&p, SAMPLE).unwrap();
        let mut m = EditModel::new(load(&p).config().cloned());
        let mut a = AutoSave::new(&m.draft);
        let home = m.draft.default_mode.clone();
        let other = m.mode_names().into_iter().find(|n| *n != home).unwrap();
        type Step = Box<dyn Fn(&mut EditModel)>;
        let (h1, h2, o1, h3) = (home.clone(), home.clone(), other.clone(), home.clone());
        let steps: Vec<(Step, bool)> = vec![
            (Box::new(|m: &mut EditModel| m.draft.tuning.scroll_mm_per_detent = 6.5), true),
            (Box::new(move |m: &mut EditModel| Gesture::Hold.set_keys(m.draft.modes.get_mut(&h1).unwrap(), "ctrl+shft")), false),
            (Box::new(move |m: &mut EditModel| Gesture::Hold.set_keys(m.draft.modes.get_mut(&h2).unwrap(), "ctrl+shift+s")), true),
            (Box::new(move |m: &mut EditModel| Gesture::Single.set_goto(m.draft.modes.get_mut(&o1).unwrap(), Some("nowhere"))), false),
            (Box::new(|m: &mut EditModel| m.draft.tuning.pressure_gamma = 9.0), false),
            (Box::new(move |m: &mut EditModel| { m.draft.modes.remove(&h3); }), false),
            (Box::new(|m: &mut EditModel| m.draft.tuning.zoom_mm_per_detent = -1.0), false),
        ];
        let mut now = Instant::now();
        for (i, (step, valid)) in steps.into_iter().enumerate() {
            step(&mut m);
            a.observe(&m.draft, now);
            for _ in 0..3 {
                now += QUIET;
                if a.due(&m, now) {
                    let r = save_atomic(&p, &m.draft);
                    if r.is_ok() {
                        m.set_on_disk(Some(m.draft.clone()));
                    }
                    a.wrote(r.map_err(|e| e.to_string()));
                }
                let text = fs::read_to_string(&p).unwrap();
                let on_disk = Config::parse(&text).unwrap_or_else(|e| panic!("step {i}: the file does not parse: {e}"));
                assert_eq!(Some(&on_disk), m.saved(), "step {i}");
            }
            assert_eq!(m.saved() == Some(&m.draft), valid, "step {i}: written iff valid");
        }
        assert_eq!(entries(&d), vec!["facet.toml"]);
        fs::remove_dir_all(&d).unwrap();
    }

    /// Whatever `render` returns is text `Config::parse` reads back to the same config.
    #[test]
    fn render_output_always_reparses_to_the_same_config() {
        let mut cfgs = vec![Config::default(), Config::parse(SAMPLE).unwrap()];
        let mut c = Config::default();
        c.tuning.scroll_mm_per_detent = f64::INFINITY;
        cfgs.push(c);
        let mut c = Config::default();
        let home = c.default_mode.clone();
        c.modes.get_mut(&home).unwrap().top_single = Some(facet_core::Trigger { keys: Some("ctrl+\"\\".into()), run: Some("echo \"hi\"\n".into()), ..Default::default() });
        cfgs.push(c);
        let mut c = Config::default();
        c.modes.get_mut(&home).unwrap().label = Some("Ünïcode \u{1F58A} 'q' \"dq\"".into());
        cfgs.push(c);
        for cfg in cfgs {
            if let Ok(text) = render(&cfg) {
                assert_eq!(Config::parse(&text).expect("rendered text parses"), cfg);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_the_old_file_and_no_temp_file() {
        use std::os::unix::fs::PermissionsExt;
        let d = scratch("readonly");
        let p = d.join("facet.toml");
        fs::write(&p, SAMPLE).unwrap();
        fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
        let r = save_atomic(&p, &Config::default());
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(r, Err(SaveError::Io(_))));
        assert_eq!(fs::read_to_string(&p).unwrap(), SAMPLE);
        assert_eq!(entries(&d), vec!["facet.toml"]);
        fs::remove_dir_all(&d).unwrap();
    }
}
