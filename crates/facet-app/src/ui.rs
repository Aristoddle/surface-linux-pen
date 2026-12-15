//! Rendering only. Every decision shown here is computed by `service`, `edit`, `store` or `system`.
//! Pen and touch rules: every target is at least 44 px (`theme::TARGET`), nothing is revealed by hover,
//! and state is never carried by colour alone (every dot sits next to words).

mod bindings;
mod pen_page;
mod pressure_page;
mod trainer_page;

use crate::control;
use crate::edit::{self, AutoSave, DeleteBlocked, EditModel, Gesture, PressureEnd, SaveState, TOP_GESTURES};
use crate::live;
use crate::nav::{self, Advanced, Page};
use crate::pen::{self, Hotspot};
use crate::service::{self, Service};
use crate::store::{self, Loaded};
use crate::system::{self, Source, SystemInfo};
use crate::theme::*;
use crate::paths;
use eframe::egui::{self, text::LayoutJob, Align, Color32, FontId, Layout, Margin, RichText, Sense, TextFormat};
use facet_core::{DeviceStatus, Mode, Tuning};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(1000);

/// Edits collected while the mode editor borrows the draft, applied afterwards.
enum Action {
    Rename,
    Delete,
    ClearReferences,
    MakeDefault,
}

pub struct App {
    cfg_path: PathBuf,
    status_path: PathBuf,
    /// `FACET_NOW_MS`: a frozen clock for showing fixtures.
    clock: Option<u64>,
    model: EditModel,
    /// Why the draft started from the defaults although a file exists (it did not parse or read).
    load_problem: Option<String>,
    /// When the draft last changed and how the last write went: decides when changes are written.
    autosave: AutoSave,
    /// The file changed on disk while a change of ours was not written yet (ours then replaces it).
    disk_changed: bool,
    service: Service,
    last_poll: Option<Instant>,
    page: Page,
    advanced: Advanced,
    /// The service switch: a snapshot to draw and a way to ask. Its commands run on a worker thread.
    control: control::Handle,
    /// The switch shows a fixed state from `FACET_FAKE_SERVICE`.
    fake_service: bool,
    /// The part of the pen whose panel is open on the Pen page.
    hotspot: Option<Hotspot>,
    /// The pen's live feed. Its worker asks for a repaint only while `live_shown` is set.
    live: live::Handle,
    live_shown: Arc<AtomicBool>,
    /// The mode picked by hand on the Pen page; None follows the pen.
    pen_mode: Option<String>,
    /// The pen's mode when the page last looked: a change drops `pen_mode`, so the page follows the pen again.
    pen_mode_seen: Option<String>,
    /// The feed's top-gesture counter when the page last looked, and when it last went up.
    top_seen: Option<u64>,
    top_flash: Option<Instant>,
    selected: String,
    rename_for: String,
    rename_buf: String,
    rename_err: Option<String>,
    confirm_delete: bool,
    /// "Restore defaults" was pressed once; the second press (Restore / Keep) decides.
    confirm_restore: bool,
    sys_source: Source,
    sys: SystemInfo,
    /// The Trainer page's session and clip. Made the first time the page is opened.
    trainer: Option<trainer_page::Trainer>,
    shot: Option<PathBuf>,
    shot_scroll: Option<f32>,
    /// `FACET_SHOT_DELAY_MS`: take the screenshot this long after start (for states that take time to reach).
    shot_after: Duration,
    shot_asked: bool,
    started: Instant,
    frames: u32,
}

impl App {
    pub fn from_env(shot: Option<PathBuf>, ctx: egui::Context) -> App {
        let env = paths::os_env;
        let (page, advanced) = nav::start(env("FACET_PAGE").as_deref());
        // A screenshot run never gets a live switch: `plan` refuses, so systemctl is not started.
        let available = control::availability(cfg!(target_os = "linux"), control::os_name(std::env::consts::OS), env("USER"), control::on_path(env("PATH"), control::SYSTEMCTL));
        let (control, fake_service) = match control::plan(env("FACET_FAKE_SERVICE").as_deref(), shot.is_some(), available) {
            control::Plan::Live(c) => {
                let ctx = ctx.clone();
                (control::Handle::spawn(c, Box::new(control::OsRunner), move || ctx.request_repaint()), false)
            }
            control::Plan::Fixed { control, fake } => (control::Handle::fixed(control), fake),
        };
        // The feed sends a line every 16 ms while the pen moves: repaint for it only while a page shows it.
        let live_shown = Arc::new(AtomicBool::new(false));
        let live = {
            let shown = live_shown.clone();
            live::Handle::spawn(live::source(env), move || {
                if shown.load(Ordering::Relaxed) {
                    ctx.request_repaint();
                }
            })
        };
        let cfg_path = paths::config_path(env);
        let loaded = store::load(&cfg_path);
        let model = EditModel::new(loaded.config().cloned());
        let selected = env("FACET_SELECT").filter(|s| model.draft.modes.contains_key(s)).unwrap_or_else(|| model.draft.default_mode.clone());
        let mut app = App {
            status_path: paths::status_path(env),
            clock: env("FACET_NOW_MS").and_then(|v| v.parse().ok()),
            load_problem: load_problem(&loaded),
            cfg_path,
            autosave: AutoSave::new(&model.draft),
            model,
            disk_changed: false,
            service: Service::Missing,
            last_poll: None,
            page,
            advanced,
            control,
            fake_service,
            hotspot: env("FACET_HOTSPOT").and_then(|k| Hotspot::from_key(&k)),
            live,
            live_shown,
            pen_mode: env("FACET_PEN_MODE").filter(|m| !m.is_empty()),
            pen_mode_seen: None,
            top_seen: None,
            top_flash: None,
            selected,
            rename_for: String::new(),
            rename_buf: String::new(),
            rename_err: None,
            confirm_delete: false,
            confirm_restore: false,
            sys_source: system::source(cfg!(target_os = "linux"), env("FACET_SYSROOT")),
            sys: SystemInfo::default(),
            trainer: None,
            shot_scroll: env("FACET_SCROLL").and_then(|v| v.parse().ok()),
            shot_after: Duration::from_millis(env("FACET_SHOT_DELAY_MS").and_then(|v| v.trim().parse().ok()).unwrap_or(0)),
            shot_asked: false,
            started: Instant::now(),
            frames: 0,
            shot,
        };
        // Screenshot runs only: make a change without anyone clicking. The first frame sees it as an edit, so it is
        // written after the quiet period like any other (a screenshot run's config is a scratch copy).
        if let Some(what) = env("FACET_SHOT_EDIT").filter(|_| app.shot.is_some()) {
            if what == "bindings" {
                // A gesture with several actions, one of them a chord that is not one yet.
                if let Some(mode) = app.model.draft.modes.get_mut(&app.selected) {
                    Gesture::Single.set_keys(mode, "ctrl+shft+s");
                    Gesture::Single.set_run(mode, "flatpak run org.example.Notes");
                }
            } else {
                app.model.draft.tuning.scroll_mm_per_detent = 6.5;
                app.model.draft.tuning.natural_scroll = false;
                app.model.draft.tuning.pressure_gamma = 0.6;
            }
        }
        app.poll();
        app
    }

    /// What is known about the pen right now: the live feed when connected, else status.json.
    fn pen_view(&self) -> pen::PenView {
        pen::view(&self.service, &self.live.snapshot(), &self.model)
    }

    fn now_ms(&self) -> u64 {
        self.clock.unwrap_or_else(service::now_ms)
    }

    /// Once a second: re-read the status file, the config file and the system page.
    fn poll(&mut self) {
        if self.last_poll.is_some_and(|t| t.elapsed() < POLL) {
            return;
        }
        self.last_poll = Some(Instant::now());
        self.service = service::read(&self.status_path, self.now_ms());
        let loaded = store::load(&self.cfg_path);
        if loaded.config() != self.model.saved() {
            // Someone else wrote the file (chezmoi, an editor). Follow it, unless a change of ours is not written
            // yet: that write then replaces their file, and the status line says so.
            let had_edits = self.model.can_revert();
            self.model.set_on_disk(loaded.config().cloned());
            if had_edits {
                self.disk_changed = true;
            } else {
                self.model.revert();
                self.autosave.sync(&self.model.draft);
            }
        }
        if !self.model.is_dirty() {
            self.disk_changed = false;
        }
        self.load_problem = load_problem(&loaded);
        if let Some(root) = self.sys_source.root() {
            self.sys = system::read(&root);
        }
    }

    /// Write the draft now. `store::save_atomic` refuses anything `Config::parse` would reject.
    fn write(&mut self) {
        let result = store::save_atomic(&self.cfg_path, &self.model.draft);
        if result.is_ok() {
            self.model.set_on_disk(Some(self.model.draft.clone()));
            self.disk_changed = false;
            self.load_problem = None;
        }
        self.autosave.wrote(result.map_err(|e| e.to_string()));
    }

    /// Once a frame, after the pages had their chance to edit the draft: write it when it has been still long enough.
    fn apply_changes(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.autosave.observe(&self.model.draft, now) {
            // Show "Saving…" at once.
            ctx.request_repaint();
        }
        if self.autosave.due(&self.model, now) {
            self.write();
        }
        if let Some(wait) = self.autosave.wait(&self.model, now) {
            ctx.request_repaint_after(wait);
        }
    }

    /// Back to the config as it was when the app started, written at once.
    fn restore_defaults(&mut self) {
        self.model.restore_defaults();
        self.autosave.sync(&self.model.draft);
        self.confirm_restore = false;
        self.confirm_delete = false;
        self.rename_for.clear();
        self.selected = self.model.draft.default_mode.clone();
        self.write();
    }

    fn undo_changes(&mut self) {
        self.confirm_restore = false;
        self.model.undo();
        self.autosave.sync(&self.model.draft);
        self.confirm_delete = false;
        self.rename_for.clear();
        self.write();
    }
}

fn load_problem(loaded: &Loaded) -> Option<String> {
    match loaded {
        Loaded::Invalid(e) | Loaded::Unreadable(e) => Some(e.clone()),
        _ => None,
    }
}

// ---------- small building blocks ----------

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(line(1.0, SEPARATOR))
        .corner_radius(R_CARD)
        .inner_margin(Margin::same(SP_LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(SIZE_SECTION).strong());
}

fn meta(text: impl Into<String>) -> RichText {
    RichText::new(text).size(SIZE_META).color(TEXT_2)
}

fn note(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(meta(text));
}

/// A row of text and dots only. Rows default to the 44 px control height, which text does not need.
fn text_row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal_wrapped(add).inner
    })
    .inner
}

fn dot(ui: &mut egui::Ui, color: Color32) {
    // As tall as a line of body text, so the dot sits on the text's centre line in wrapped rows.
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 20.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
}

/// A choice that is on or off. Selected = soft accent fill, accent border and a check mark.
fn chip(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let text = if selected { format!("\u{2714}  {label}") } else { label.to_string() };
    let button = egui::Button::new(RichText::new(text).color(TEXT))
        .min_size(egui::vec2(TARGET, TARGET))
        .fill(if selected { accent_soft() } else { ELEVATED })
        .stroke(line(1.0, if selected { accent_border() } else { SEPARATOR }));
    ui.add(button)
}

fn button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    ui.add_enabled(enabled, egui::Button::new(label).min_size(egui::vec2(TARGET, TARGET)))
}

/// The one primary action of a bar. Soft accent, never a solid cyan block.
fn primary_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(label).strong().color(TEXT))
        .min_size(egui::vec2(120.0, TARGET))
        .fill(accent_soft())
        .stroke(line(1.0, ACCENT));
    ui.add_enabled(enabled, b)
}

fn danger_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(label).color(TEXT)).min_size(egui::vec2(TARGET, TARGET)).fill(tint(DANGER)).stroke(line(1.0, DANGER));
    ui.add_enabled(enabled, b)
}

fn banner(ui: &mut egui::Ui, color: Color32, title: &str, detail: &str, mono_detail: bool) {
    egui::Frame::new()
        .fill(tint(color))
        .stroke(line(1.0, color))
        .corner_radius(R_CARD)
        .inner_margin(Margin::symmetric(SP_LG as i8, SP_MD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            text_row(ui, |ui| {
                dot(ui, color);
                ui.label(RichText::new(title).strong().size(SIZE_SECTION));
            });
            if !detail.is_empty() {
                let t = RichText::new(detail).color(TEXT);
                ui.label(if mono_detail { t.monospace() } else { t.size(SIZE_META) });
            }
        });
}

fn text_field(ui: &mut egui::Ui, buf: &mut String, hint: &str) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(buf)
            .hint_text(hint)
            .desired_width(300.0)
            .min_size(egui::vec2(0.0, TARGET))
            .vertical_align(Align::Center)
            .margin(Margin::symmetric(SP_MD as i8, 8)),
    )
}

/// − slider + : the slider for a drag, the buttons for exact single steps with a pen. Returns true when the
/// value changed.
fn stepped_f64(ui: &mut egui::Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64, unit: &str) -> bool {
    let (lo, hi) = (*range.start(), *range.end());
    let before = *value;
    // Decimals the step needs: 0.1 -> 1, 0.05 and 0.01 -> 2.
    let decimals: usize = if (step * 10.0).fract().abs() < 1e-9 { 1 } else { 2 };
    ui.horizontal(|ui| {
        if button(ui, *value > lo, "\u{2212}").clicked() {
            *value -= step;
        }
        ui.scope(|ui| {
            ui.visuals_mut().selection.bg_fill = ACCENT;
            ui.add(egui::Slider::new(value, range).step_by(step).fixed_decimals(decimals).suffix(unit).trailing_fill(true));
        });
        if button(ui, *value < hi, "+").clicked() {
            *value += step;
        }
    });
    // Keep the file tidy: on the step grid, no float dust, inside the offered range.
    let scale = 10f64.powi(decimals as i32);
    *value = ((*value / step).round() * step * scale).round() / scale;
    *value = value.clamp(lo, hi);
    *value != before
}

fn bar(ui: &mut egui::Ui, fraction: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), Sense::hover());
    ui.painter().rect_filled(rect, 5.0, TRACK);
    let mut fill = rect;
    fill.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    ui.painter().rect_filled(fill, 5.0, ACCENT);
}

fn kv(ui: &mut egui::Ui, key: &str, value: impl Into<String>) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(key).color(TEXT_2));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(value).color(TEXT)));
        });
    });
}

fn two_line(title: &str, sub: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(title, 0.0, TextFormat { font_id: FontId::proportional(SIZE_BODY), color: TEXT, ..Default::default() });
    job.append(&format!("\n{sub}"), 0.0, TextFormat { font_id: FontId::proportional(SIZE_META), color: TEXT_2, ..Default::default() });
    job
}

// ---------- header ----------

impl App {
    fn header(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::new().fill(SURFACE).inner_margin(Margin::symmetric(SP_XL as i8, SP_LG as i8));
        egui::TopBottomPanel::top("header").frame(frame).show(ctx, |ui| {
            let live = self.service.running();
            let status = self.service.status().cloned();
            // The live feed names the mode the moment it changes; status.json follows within seconds.
            let view = self.pen_view();
            let default_mode = status.as_ref().map(|s| s.default_mode.clone()).unwrap_or_else(|| self.model.draft.default_mode.clone());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Facet").size(SIZE_DISPLAY).strong());
                ui.add_space(SP_MD);
                match &view.mode {
                    // The Pen page marks the pen's mode on its own tabs.
                    Some(_) if self.page == Page::Pen => {}
                    Some((name, label)) => {
                        let current = view.current();
                        egui::Frame::new()
                            .fill(if current { accent_soft() } else { ELEVATED })
                            .stroke(line(1.0, if current { accent_border() } else { SEPARATOR }))
                            .corner_radius(R_CONTROL)
                            .inner_margin(Margin::symmetric(SP_MD as i8, 6))
                            .show(ui, |ui| {
                                ui.label(meta(if current { "Mode" } else { "Last known mode" }));
                                ui.label(RichText::new(label).size(SIZE_SECTION).strong().color(if current { TEXT } else { TEXT_2 }));
                            });
                        // The Pen page marks the pen's mode on its own tabs.
                        if self.page != Page::Pen {
                            let home = if *name == default_mode { "this is the default mode".to_string() } else { format!("default is {default_mode}") };
                            ui.label(meta(format!("{name} \u{00B7} {home}")));
                        }
                    }
                    None => {
                        ui.label(RichText::new("Mode unknown").color(TEXT_2));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for page in Page::ALL.iter().rev() {
                        if chip_tab(ui, self.page == *page, page.title()).clicked() {
                            self.page = *page;
                        }
                    }
                });
            });

            if let Some(detail) = self.service.not_running_detail(&self.status_path) {
                banner(ui, WARNING, "Pen service not running", &detail, false);
            }
            if let Some(st) = &status {
                if let Some(err) = &st.config_error {
                    banner(ui, DANGER, "Config error: the service is still using the last valid config", err, true);
                }
                for n in [service::version_note(st), service::config_path_note(st, &self.cfg_path)].into_iter().flatten() {
                    text_row(ui, |ui| {
                        dot(ui, WARNING);
                        ui.label(meta(n));
                    });
                }
            }

            // The Pen page shows the devices next to the service switch and the last gesture on the picture;
            // the Trainer page shows the pen's live state itself.
            if matches!(self.page, Page::Pen | Page::Trainer) {
                return;
            }
            ui.columns(3, |cols| {
                device_tile(&mut cols[0], "Stylus", status.as_ref().map(|s| &s.stylus), live, "Screen digitizer not found");
                device_tile(&mut cols[1], "Top button", status.as_ref().map(|s| &s.top_button), live, "Pen asleep or out of range");
                tile(&mut cols[2], |ui| {
                    ui.label(meta(if live || status.is_none() { "Last top-button gesture" } else { "Last top-button gesture (last known)" }));
                    match &status {
                        Some(st) => {
                            let g = st.last_top.as_deref().map(service::gesture_title).unwrap_or("None yet");
                            ui.label(RichText::new(g).color(if live { TEXT } else { TEXT_2 }));
                            ui.label(meta(format!("{} frames \u{00B7} {} wheel steps since start", st.frames, st.wheel_steps)));
                        }
                        None => {
                            ui.label(RichText::new("Unknown").color(TEXT_2));
                            ui.label(meta("No status to read"));
                        }
                    }
                });
            });
        });
    }
}

fn chip_tab(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(label).color(TEXT).strong())
        .min_size(egui::vec2(96.0, TARGET))
        .fill(if selected { accent_soft() } else { Color32::TRANSPARENT })
        .stroke(line(1.0, if selected { accent_border() } else { SEPARATOR }));
    ui.add(b)
}

fn tile(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(ELEVATED).corner_radius(R_CARD).inner_margin(Margin::symmetric(SP_LG as i8, SP_MD as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(62.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        add(ui);
    });
}

/// (dot colour, state, detail) for one input device from the status file.
fn device_state(dev: Option<&DeviceStatus>, absent_hint: &str) -> (Color32, &'static str, String) {
    match dev {
        None => (TEXT_2, "Unknown", "No status to read".to_string()),
        Some(DeviceStatus { node: None, .. }) => (TEXT_2, "Not connected", absent_hint.to_string()),
        Some(DeviceStatus { node: Some(n), grabbed: true }) => (FRESH, "Grabbed by Facet", n.clone()),
        Some(DeviceStatus { node: Some(n), grabbed: false }) => (WARNING, "Present, not grabbed", n.clone()),
    }
}

fn device_tile(ui: &mut egui::Ui, title: &str, dev: Option<&DeviceStatus>, live: bool, absent_hint: &str) {
    tile(ui, |ui| {
        ui.label(meta(if live || dev.is_none() { title.to_string() } else { format!("{title} (last known)") }));
        let (color, state, detail) = device_state(dev, absent_hint);
        text_row(ui, |ui| {
            dot(ui, if live { color } else { TEXT_2 });
            ui.label(RichText::new(state).color(if live { TEXT } else { TEXT_2 }));
        });
        ui.label(meta(detail));
    });
}

// ---------- status line ----------

impl App {
    /// One thin line at the bottom: whether the file holds what is shown, where it is, and Undo.
    fn status_line(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::new().fill(SURFACE).inner_margin(Margin::symmetric(SP_XL as i8, 4));
        let problem = self.load_problem.as_deref().map(store::one_line);
        let state = self.autosave.state(&self.model, problem.as_deref());
        let (color, text) = match &state {
            SaveState::Saved => (FRESH, self.service.saved_notice().to_string()),
            SaveState::Saving => (ACCENT, "Saving\u{2026}".to_string()),
            SaveState::NotSaved { reason, error } => (if *error { DANGER } else { WARNING }, format!("Not saved: {reason}")),
        };
        egui::TopBottomPanel::bottom("status_line").frame(frame).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, self.model.can_undo(), "Undo changes").clicked() {
                        self.undo_changes();
                    }
                    if self.confirm_restore {
                        if button(ui, true, "Keep").clicked() {
                            self.confirm_restore = false;
                        }
                        if danger_button(ui, true, "Restore").clicked() {
                            self.restore_defaults();
                        }
                        ui.label(RichText::new("Every mode, binding and tuning value goes back to Facet's defaults.").size(SIZE_META).color(WARNING));
                    } else if button(ui, self.model.can_restore_defaults(), "Restore defaults").clicked() {
                        self.confirm_restore = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| {
                        ui.spacing_mut().interact_size.y = 0.0;
                        dot(ui, color);
                        ui.label(RichText::new(text).color(TEXT));
                        ui.label(meta(paths::shown(&self.cfg_path)));
                        if self.disk_changed {
                            ui.label(RichText::new("facet.toml changed on disk while you were editing; your change replaces it.").size(SIZE_META).color(WARNING));
                        }
                    });
                });
            });
        });
    }
}

// ---------- modes ----------

impl App {
    fn modes_page(&mut self, ui: &mut egui::Ui) {
        if !self.model.draft.modes.contains_key(&self.selected) {
            self.selected = self.model.draft.default_mode.clone();
        }
        if self.rename_for != self.selected {
            self.rename_for = self.selected.clone();
            self.rename_buf = self.selected.clone();
            self.rename_err = None;
            self.confirm_delete = false;
        }
        let names = self.model.mode_names();
        egui::SidePanel::left("mode_list")
            .resizable(false)
            .exact_width(270.0)
            .frame(egui::Frame::new().inner_margin(Margin { right: SP_LG as i8, ..Margin::ZERO }))
            .show_inside(ui, |ui| {
                section(ui, "Modes");
                egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                    for name in &names {
                        let selected = *name == self.selected;
                        let sub = if self.model.is_default(name) { format!("{name} \u{00B7} default") } else { name.clone() };
                        let b = egui::Button::new(two_line(&self.model.display_label(name), &sub))
                            .fill(if selected { accent_soft() } else { SURFACE })
                            .stroke(line(1.0, if selected { accent_border() } else { SEPARATOR }));
                        if ui.add(b.min_size(egui::vec2(0.0, 60.0))).clicked() {
                            self.selected = name.clone();
                        }
                    }
                    if ui.add(egui::Button::new("+  Add mode").min_size(egui::vec2(0.0, TARGET))).clicked() {
                        self.selected = self.model.add_mode();
                    }
                    });
                });
            });
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(Margin { left: SP_LG as i8, ..Margin::ZERO })).show_inside(ui, |ui| {
            self.page_scroll().show(ui, |ui| self.mode_editor(ui, &names));
        });
    }

    fn mode_editor(&mut self, ui: &mut egui::Ui, names: &[String]) {
        let name = self.selected.clone();
        let is_default = self.model.is_default(&name);
        let default_name = self.model.draft.default_mode.clone();
        let default_label = self.model.display_label(&default_name);
        let labels: Vec<(String, String)> = names.iter().map(|n| (n.clone(), self.model.display_label(n))).collect();
        let blocked = self.model.delete_blocked(&name);
        let mut action = None;

        // The engine's safety rule, stated where modes are edited.
        egui::Frame::new().fill(accent_soft()).stroke(line(1.0, accent_border())).corner_radius(R_CARD).inner_margin(Margin::same(SP_LG as i8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(RichText::new("Way back").strong());
            ui.label(format!(
                "If top hold is unbound in a mode other than the default, holding the top button returns to the default mode ({default_label}). Bind it there and that mode needs another way back, such as a side double-click."
            ));
        });

        let Some(mode) = self.model.draft.modes.get_mut(&name) else { return };

        card(ui, |ui| {
            section(ui, "Name and label");
            note(ui, "Name: the key in facet.toml and what the service reports. Lowercase letters, digits, - and _.");
            ui.horizontal(|ui| {
                text_field(ui, &mut self.rename_buf, "mode name");
                if button(ui, self.rename_buf != name, "Rename").clicked() {
                    action = Some(Action::Rename);
                }
            });
            if let Some(e) = &self.rename_err {
                ui.label(RichText::new(e).color(DANGER));
            } else if self.rename_buf != name {
                note(ui, "Rename also updates every gesture that switches to this mode.");
            }
            note(ui, "Label: the short name shown in the HUD and in this app.");
            let mut label = mode.label.clone().unwrap_or_default();
            if text_field(ui, &mut label, &name).changed() {
                mode.label = (!label.is_empty()).then_some(label);
            }
            if is_default {
                text_row(ui, |ui| {
                    dot(ui, ACCENT);
                    ui.label("Default mode: the pen starts here and comes back here.");
                });
            } else if button(ui, true, "Make this the default mode").clicked() {
                action = Some(Action::MakeDefault);
            }
        });

        for (h, title) in [(Hotspot::Tip, "Tip on the screen"), (Hotspot::Side, "Side button + tip"), (Hotspot::Eraser, "Eraser end on the screen")] {
            card(ui, |ui| {
                section(ui, title);
                drag_editor(ui, mode, h);
            });
        }
        let cx = bindings::Binding { mode_name: &name, is_default, default_label: &default_label, labels: &labels };
        card(ui, |ui| {
            section(ui, "Side button");
            note(ui, "Two quick side clicks while the pen hovers. Each gesture can do any mix of the four actions; they fire together.");
            bindings::binding_editor(ui, mode, Gesture::SideDouble, &cx);
            side_double_cost(ui, mode);
        });

        card(ui, |ui| {
            section(ui, "Top button");
            note(ui, "Needs the pen's Bluetooth link. The pen decides single, double or hold itself and reports once, after you let go.");
            for g in TOP_GESTURES {
                ui.add_space(SP_MD);
                bindings::binding_editor(ui, mode, g, &cx);
            }
        });

        card(ui, |ui| {
            section(ui, "Idle timeout");
            if is_default {
                note(ui, "The default mode never times out: there is nowhere to fall back to.");
                if let Some(t) = mode.timeout_s {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(meta(format!("facet.toml has timeout_s = {t} here. The service ignores it.")));
                        if button(ui, true, "Remove it").clicked() {
                            mode.timeout_s = None;
                        }
                    });
                }
                return;
            }
            note(ui, format!("Return to {default_label} after this long without pen activity."));
            ui.horizontal_wrapped(|ui| {
                if chip(ui, mode.timeout_s.is_none(), "Stay until switched").clicked() {
                    mode.timeout_s = None;
                }
                if chip(ui, mode.timeout_s.is_some(), "Return after idle").clicked() && mode.timeout_s.is_none() {
                    mode.timeout_s = Some(edit::TIMEOUT_DEFAULT_S);
                }
            });
            if let Some(t) = mode.timeout_s.as_mut() {
                ui.horizontal(|ui| {
                    if button(ui, *t > edit::TIMEOUT_MIN_S, "\u{2212}").clicked() {
                        *t = t.saturating_sub(5);
                    }
                    ui.scope(|ui| {
                        ui.visuals_mut().selection.bg_fill = ACCENT;
                        ui.add(egui::Slider::new(t, edit::TIMEOUT_MIN_S..=edit::TIMEOUT_MAX_S).logarithmic(true).suffix(" s").trailing_fill(true));
                    });
                    if button(ui, *t < edit::TIMEOUT_MAX_S, "+").clicked() {
                        *t += 5;
                    }
                });
                *t = (*t).clamp(edit::TIMEOUT_MIN_S, edit::TIMEOUT_MAX_S);
                note(ui, format!("Range {} s to {} min. The buttons step by 5 s.", edit::TIMEOUT_MIN_S, edit::TIMEOUT_MAX_S / 60));
            }
        });

        card(ui, |ui| {
            section(ui, "Delete");
            match &blocked {
                Some(DeleteBlocked::IsDefault) => {
                    ui.label("The default mode cannot be deleted. Make another mode the default first.");
                }
                Some(DeleteBlocked::Referenced(refs)) => {
                    ui.label("Other modes switch to this one. Point them somewhere else, or clear them:");
                    for r in refs {
                        text_row(ui, |ui| {
                            dot(ui, WARNING);
                            ui.label(RichText::new(r.to_string()).monospace());
                        });
                    }
                    let n = refs.len();
                    if button(ui, true, &format!("Clear {n} reference{} (those gestures stop switching mode)", if n == 1 { "" } else { "s" })).clicked() {
                        action = Some(Action::ClearReferences);
                    }
                }
                Some(DeleteBlocked::NoSuchMode) => {}
                None => {
                    if !self.confirm_delete {
                        if button(ui, true, "Delete this mode").clicked() {
                            self.confirm_delete = true;
                        }
                    } else {
                        ui.label(format!("Delete \"{name}\"? It is gone from facet.toml at once. Undo changes brings back the config the app started with."));
                        ui.horizontal(|ui| {
                            if danger_button(ui, true, "Delete").clicked() {
                                action = Some(Action::Delete);
                            }
                            if button(ui, true, "Keep").clicked() {
                                self.confirm_delete = false;
                            }
                        });
                    }
                }
            }
        });

        match action {
            Some(Action::Rename) => {
                let new = self.rename_buf.trim().to_string();
                match self.model.rename_mode(&name, &new) {
                    Ok(()) => {
                        self.selected = new.clone();
                        self.rename_for = new.clone();
                        self.rename_buf = new;
                        self.rename_err = None;
                    }
                    Err(e) => self.rename_err = Some(e.to_string()),
                }
            }
            Some(Action::MakeDefault) => {
                self.model.set_default(&name);
            }
            Some(Action::ClearReferences) => {
                self.model.clear_references(&name);
            }
            Some(Action::Delete) => {
                if self.model.delete_mode(&name).is_ok() {
                    self.selected = self.model.draft.default_mode.clone();
                }
                self.confirm_delete = false;
            }
            None => {}
        }
    }
}

// ---------- shared by the Pen page and the mode editor ----------

/// The side button + drag choice of one mode.
/// What touching the screen with a part does in a mode: the question, the three choices, what the choice means.
fn drag_editor(ui: &mut egui::Ui, mode: &mut Mode, h: Hotspot) {
    note(ui, h.drag_question());
    ui.horizontal_wrapped(|ui| {
        for a in pen::DRAG_ACTIONS {
            if chip(ui, h.drag(mode) == Some(a), h.drag_title(a)).clicked() {
                h.set_drag(mode, a);
            }
        }
    });
    note(ui, h.drag_explain(mode));
}

/// The 0.4 s a bound side double-click costs a single hover click, said where the binding is edited.
fn side_double_cost(ui: &mut egui::Ui, mode: &Mode) {
    if Gesture::SideDouble.trigger(mode).is_some() && !edit::never_clicks(mode) {
        note(ui, "While this is bound, a single side click in hover waits 0.4 s to see whether a second one follows. Side + touching the screen is never delayed.");
    }
}

// ---------- tuning ----------

#[allow(dead_code)]
fn tuning_page(ui: &mut egui::Ui, t: &mut Tuning) {
    let defaults = Tuning::default();
    card(ui, |ui| {
        section(ui, "Scroll speed");
        note(ui, "Pen travel for one wheel step while scrolling. Smaller = faster.");
        stepped_f64(ui, &mut t.scroll_mm_per_detent, 0.5..=20.0, 0.1, " mm per step");
        note(ui, format!("Range 0.5 to 20 mm. Default {:.1} mm.", defaults.scroll_mm_per_detent));
    });
    card(ui, |ui| {
        section(ui, "Zoom speed");
        note(ui, "Pen travel for one zoom step. Smaller = faster.");
        stepped_f64(ui, &mut t.zoom_mm_per_detent, 0.5..=40.0, 0.1, " mm per step");
        note(ui, format!("Range 0.5 to 40 mm. Default {:.1} mm.", defaults.zoom_mm_per_detent));
    });
    card(ui, |ui| {
        section(ui, "Drag threshold");
        note(ui, "With the side button held, a touch that moves less than this is a right click, not a drag.");
        stepped_f64(ui, &mut t.drag_threshold_mm, 0.0..=10.0, 0.1, " mm");
        note(ui, format!("Range 0 to 10 mm. Default {:.1} mm. At 0 every side + touch is a drag.", defaults.drag_threshold_mm));
    });
    card(ui, |ui| {
        section(ui, "Scroll direction");
        ui.horizontal_wrapped(|ui| {
            if chip(ui, t.natural_scroll, "Natural").clicked() {
                t.natural_scroll = true;
            }
            if chip(ui, !t.natural_scroll, "Wheel").clicked() {
                t.natural_scroll = false;
            }
        });
        note(ui, if t.natural_scroll { "The page follows the pen, like a touchscreen. This is the default." } else { "Like a mouse wheel: moving the pen down scrolls down." });
    });
    card(ui, |ui| {
        section(ui, "Tip feel");
        note(ui, "How hard you press against how much pressure apps receive. Stretch the range this pen really reports to the full range.");
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.label("Lightest touch");
            if stepped_f64(ui, &mut t.pressure_floor, 0.0..=0.94, 0.01, "") {
                edit::settle_pressure(t, PressureEnd::Floor);
            }
            note(ui, format!("Raw pressure that becomes 0, as a fraction of the pen's range. Default {:.2}.", defaults.pressure_floor));
            ui.add_space(SP_MD);
            ui.label("Full pressure");
            if stepped_f64(ui, &mut t.pressure_ceiling, 0.06..=1.0, 0.01, "") {
                edit::settle_pressure(t, PressureEnd::Ceiling);
            }
            note(ui, format!("Raw pressure that counts as a full press. Default {:.2}. Kept at least {:.2} above the lightest touch.", defaults.pressure_ceiling, edit::PRESSURE_MIN_SPAN));
            ui.add_space(SP_MD);
            ui.label("Curve");
            stepped_f64(ui, &mut t.pressure_gamma, 0.2..=5.0, 0.05, "");
            note(ui, format!("1.00 is a straight line. Below 1 is softer (more ink for less force), above 1 is firmer. Default {:.2}.", defaults.pressure_gamma));
            pressure_preview(&mut cols[1], t);
        });
    });
    card(ui, |ui| {
        ui.horizontal(|ui| {
            if button(ui, *t != defaults, "Reset tuning to defaults").clicked() {
                *t = defaults.clone();
            }
            note(ui, "Written at once, like every change here.");
        });
    });
}

/// The tip-feel curve as the service will apply it (`edit::pressure_curve` = `Tuning::map_pressure`).
#[allow(dead_code)]
fn pressure_preview(ui: &mut egui::Ui, t: &Tuning) {
    use egui::{pos2, vec2, Align2, Shape};
    ui.label(meta("Preview: what apps receive"));
    let side = ui.available_width().min(300.0);
    let (outer, _) = ui.allocate_exact_size(vec2(side, side * 0.72 + 26.0), Sense::hover());
    let plot = egui::Rect::from_min_max(pos2(outer.left() + 6.0, outer.top() + 6.0), pos2(outer.right() - 6.0, outer.bottom() - 26.0));
    let p = ui.painter();
    p.rect_filled(plot, R_CONTROL, CANVAS);
    let at = |x: f32, y: f32| pos2(plot.left() + x * plot.width(), plot.bottom() - y * plot.height());
    // The untouched pen for comparison: raw pressure straight through.
    p.extend(Shape::dashed_line(&[at(0.0, 0.0), at(1.0, 1.0)], line(1.0, SEPARATOR), 6.0, 5.0));
    for (x, name) in [(t.pressure_floor as f32, "lightest"), (t.pressure_ceiling as f32, "full")] {
        p.line_segment([at(x, 0.0), at(x, 1.0)], line(1.0, SEPARATOR));
        p.text(pos2(at(x, 0.0).x, plot.bottom() + 4.0), Align2::CENTER_TOP, name, FontId::proportional(SIZE_META), TEXT_2);
    }
    let points: Vec<egui::Pos2> = edit::pressure_curve(t, 97).into_iter().map(|[x, y]| at(x, y)).collect();
    p.add(Shape::line(points, line(2.5, ACCENT)));
    p.text(plot.left_top() + vec2(8.0, 6.0), Align2::LEFT_TOP, "apps receive", FontId::proportional(SIZE_META), TEXT_2);
    p.text(plot.right_bottom() + vec2(-8.0, -6.0), Align2::RIGHT_BOTTOM, "you press", FontId::proportional(SIZE_META), TEXT_2);
}

// ---------- system ----------

fn system_page(ui: &mut egui::Ui, source: &Source, s: &SystemInfo) {
    match source {
        Source::Unavailable => {
            card(ui, |ui| {
                section(ui, "System");
                ui.label("Not available on this OS.");
                note(ui, "This page reads Linux sysfs and procfs. On a Surface it shows power profile, zram, swappiness, memory, battery and thermals.");
            });
            return;
        }
        Source::Fixture(p) => {
            text_row(ui, |ui| {
                dot(ui, WARNING);
                ui.label(meta(format!("Fixture data from {} (FACET_SYSROOT), not this machine.", paths::shown(p))));
            });
        }
        Source::Host => {}
    }
    let missing = |ui: &mut egui::Ui, what: &str| note(ui, format!("{what}: not reported by this kernel."));
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        card(ui, |ui| {
            section(ui, "Power profile");
            match &s.power_profile {
                Some(p) => {
                    ui.label(RichText::new(p).size(SIZE_DISPLAY));
                    if !s.power_profile_choices.is_empty() {
                        note(ui, format!("Offered by the firmware: {}", s.power_profile_choices.join(", ")));
                    }
                }
                None => missing(ui, "ACPI platform profile"),
            }
        });
        card(ui, |ui| {
            section(ui, "Memory");
            match &s.memory {
                Some(m) => {
                    ui.label(RichText::new(format!("{} of {} in use", system::fmt_kb(m.used_kb()), system::fmt_kb(m.total_kb))).size(SIZE_DISPLAY));
                    bar(ui, m.used_fraction());
                    kv(ui, "Available", system::fmt_kb(m.available_kb));
                    kv(ui, "Swap in use", format!("{} of {}", system::fmt_kb(m.swap_used_kb()), system::fmt_kb(m.swap_total_kb)));
                }
                None => missing(ui, "/proc/meminfo"),
            }
            match s.swappiness {
                Some(v) => kv(ui, "Swappiness (vm.swappiness)", v.to_string()),
                None => missing(ui, "vm.swappiness"),
            }
        });
        card(ui, |ui| {
            section(ui, "zram");
            if s.zram.is_empty() {
                note(ui, "No zram device is set up.");
            }
            for z in &s.zram {
                ui.label(RichText::new(format!("{} \u{00B7} {}", z.name, system::fmt_bytes(z.disksize_bytes))).size(SIZE_SECTION));
                kv(ui, "Data stored", system::fmt_bytes(z.orig_bytes));
                kv(ui, "RAM used for it", system::fmt_bytes(z.mem_used_bytes));
                kv(ui, "Compression", z.ratio().map(|r| format!("{r:.2} : 1")).unwrap_or_else(|| "nothing stored yet".into()));
                kv(ui, "Algorithm", z.algorithm.clone().unwrap_or_else(|| "unknown".into()));
            }
        });
        let ui = &mut cols[1];
        card(ui, |ui| {
            section(ui, "Battery");
            if s.batteries.is_empty() {
                note(ui, "No battery reported.");
            }
            for b in &s.batteries {
                let pct = b.capacity_pct.map(|p| format!("{p} %")).unwrap_or_else(|| "unknown".into());
                ui.label(RichText::new(format!("{pct} \u{00B7} {}", b.status.as_deref().unwrap_or("state unknown"))).size(SIZE_DISPLAY));
                bar(ui, b.capacity_pct.unwrap_or(0) as f32 / 100.0);
                let opt = |v: Option<String>| v.unwrap_or_else(|| "not reported".into());
                kv(ui, "Power draw", opt(b.power_w.map(|w| format!("{w:.1} W"))));
                kv(ui, "Charge", opt(b.energy_now_wh.zip(b.energy_full_wh).map(|(n, f)| format!("{n:.1} of {f:.1} Wh"))));
                kv(ui, "Health (full vs design)", opt(b.health_pct().map(|h| format!("{h:.0} %"))));
                kv(ui, "Cycles", opt(b.cycle_count.map(|c| c.to_string())));
                note(ui, b.name.clone());
            }
        });
        card(ui, |ui| {
            section(ui, "Thermals");
            if s.thermals.is_empty() {
                note(ui, "No thermal zones reported.");
            }
            for t in &s.thermals {
                kv(ui, &t.kind, format!("{:.1} \u{00B0}C", t.temp_c));
            }
        });
    });
    note(ui, "Read-only. This app does not change system settings. Refreshes every second.");
}

// ---------- frame ----------

/// Once, when the desktop's own scale is known: set the zoom that brings the UI to its intended size and size the
/// window for it.
fn fit_scale(ctx: &egui::Context) {
    let id = egui::Id::new("facet-scale-fitted");
    let step: u8 = ctx.data(|d| d.get_temp(id)).unwrap_or(0);
    let Some(native) = ctx.native_pixels_per_point() else { return };
    match step {
        0 => ctx.set_zoom_factor(paths::ui_scale(paths::os_env, cfg!(target_os = "linux"), native)),
        // A frame later, so the size is asked for in points of the new zoom.
        // Wait for the window's first real size, then one more frame so the new zoom is in effect.
        1 if ctx.screen_rect().width() > 5000.0 => {
            ctx.request_repaint();
            return;
        }
        1 => {
            let [w, h] = paths::window_size(paths::os_env).unwrap_or(paths::WINDOW);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
            if std::env::var_os("FACET_DEBUG_SCALE").is_some() {
                eprintln!("scale: native {native} zoom {} ppp {} screen {:?}", ctx.zoom_factor(), ctx.pixels_per_point(), ctx.screen_rect());
            }
        }
        _ => return,
    }
    ctx.data_mut(|d| d.insert_temp(id, step + 1));
    ctx.request_repaint();
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        fit_scale(ctx);
        self.poll();
        self.live_shown.store(matches!(self.page, Page::Pen | Page::Trainer), Ordering::Relaxed);
        self.header(ctx);
        // The Trainer edits nothing: no status line there.
        if self.page != Page::Trainer {
            self.status_line(ctx);
        }
        let frame = egui::Frame::new().fill(CANVAS).inner_margin(Margin::same(SP_XL as i8));
        if self.page == Page::Advanced {
            let tabs = egui::Frame::new().fill(CANVAS).inner_margin(Margin { left: SP_XL as i8, right: SP_XL as i8, top: SP_LG as i8, bottom: 0 });
            egui::TopBottomPanel::top("advanced_tabs").frame(tabs).show_separator_line(false).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for a in Advanced::ALL {
                        if chip_tab(ui, self.advanced == a, a.title()).clicked() {
                            self.advanced = a;
                        }
                    }
                    ui.label(meta("Every mode in one list, and the speed and tip-feel settings. The Pen page edits the same modes, part by part."));
                });
            });
        }
        if self.page != Page::Trainer {
            self.trainer_hidden();
        }
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| match (self.page, self.advanced) {
            (Page::Trainer, _) => {
                self.page_scroll().show(ui, |ui| self.trainer_page(ui));
            }
            (Page::Pen, _) => {
                self.page_scroll().show(ui, |ui| self.pen_page(ui));
            }
            (Page::Advanced, Advanced::Modes) => self.modes_page(ui),
            (Page::Advanced, Advanced::Tuning) => {
                self.page_scroll().show(ui, |ui| self.pressure_page(ui));
            }
            (Page::System, _) => {
                self.page_scroll().show(ui, |ui| system_page(ui, &self.sys_source, &self.sys));
            }
        });
        self.apply_changes(ctx);
        self.screenshot(ctx);
        ctx.request_repaint_after(POLL);
    }
}

impl App {
    /// The page's scroll area. A screenshot run can start it scrolled (`FACET_SCROLL=<px>`).
    fn page_scroll(&self) -> egui::ScrollArea {
        let area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        match self.shot_scroll {
            Some(px) if self.shot.is_some() => area.vertical_scroll_offset(px),
            _ => area,
        }
    }

    /// `FACET_SHOT=<file.png>`: after a few frames, save what the window shows and quit.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.shot.clone() else { return };
        self.frames += 1;
        // A Trainer clip still decoding would be caught on an early frame: wait for it.
        let clip_ready = self.trainer.as_ref().is_none_or(|t| t.clip_ready());
        if self.frames >= 8 && !self.shot_asked && self.started.elapsed() >= self.shot_after && clip_ready {
            self.shot_asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            let [w, h] = img.size;
            match image::save_buffer(&path, img.as_raw(), w as u32, h as u32, image::ColorType::Rgba8) {
                Ok(()) => println!("screenshot {w}x{h} -> {}", path.display()),
                Err(e) => eprintln!("screenshot failed: {e}"),
            }
            self.shot = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}
