//! The Trainer page: one pen gesture at a time. A rendered clip shows the gesture, the live strip shows what
//! the pen reports, and the step ticks itself when `trainer::detect` sees the gesture in the live feed.
//! Rendering only: the steps and detectors are in `trainer`, the feed in `live`, the clips in `clip`.

use super::*;
use crate::clip;
use crate::live::Feed;
use crate::trainer::{Names, Outcome, Phase, Session, Step};
use eframe::egui::{pos2, vec2, Align2, Rect, StrokeKind};

/// Below this page width the clip sits above the text instead of beside it.
const SIDE_BY_SIDE: f32 = 1040.0;

pub(super) struct Trainer {
    /// Number of the next feed line to take.
    cursor: u64,
    session: Session,
    /// The clip of the step that is showing. None on the summary and while another page is open.
    player: Option<clip::Player>,
    /// Zero of the session's clock.
    epoch: Instant,
    /// Screenshots: steps to skip on arrival, and a clip frame to hold.
    auto_skip: Vec<Step>,
    pin_frame: Option<usize>,
    /// The page was hidden: what the pen did meanwhile must not count.
    away: bool,
    /// The feed connection the session's knowledge comes from (`live::Snapshot::connections`).
    connection: u64,
}

impl Trainer {
    pub(super) fn from_env(env: impl Fn(&str) -> Option<String>, is_shot: bool) -> Trainer {
        let mut session = Session::new();
        // Development and screenshots: FACET_TRAINER_STEP=<step key> opens at that step.
        if let Some(step) = env("FACET_TRAINER_STEP").and_then(|k| Step::from_key(&k)) {
            session.jump(Step::ALL.iter().position(|s| *s == step).unwrap_or(0), 0);
        }
        let auto_skip = if is_shot { env("FACET_SHOT_SKIP").map(|v| v.split(',').filter_map(Step::from_key).collect()).unwrap_or_default() } else { Vec::new() };
        let pin_frame = if is_shot { env("FACET_CLIP_FRAME").and_then(|v| v.trim().parse().ok()) } else { None };
        Trainer { cursor: 0, session, player: None, epoch: Instant::now(), auto_skip, pin_frame, away: false, connection: 0 }
    }

    /// Screenshots: the clip that is showing has every frame decoded (or there is none, or it failed).
    pub(super) fn clip_ready(&self) -> bool {
        self.player.as_ref().is_none_or(|p| p.loaded() || p.problem.is_some())
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// Another page is showing: free the clip, and remember to drop what the pen does meanwhile.
    pub(super) fn hide(&mut self) {
        self.player = None;
        self.away = true;
    }

    /// Feed the session and keep the right clip loaded. Called once per frame while the page shows. `home` is
    /// the default mode's name.
    fn advance(&mut self, ctx: &egui::Context, feed: &live::Handle, snap: &live::Snapshot, home: &str) {
        let now = self.now_ms();
        self.session.set_home(Some(home));
        let new = feed.take_new(&mut self.cursor);
        let broken = matches!(snap.feed, Feed::Unavailable(_) | Feed::Connecting);
        let fresh = snap.connections != self.connection;
        self.connection = snap.connections;
        if broken || fresh {
            // Not one continuous feed: what the session knew is stale (see `Session::interrupt`). The first
            // line of the new connection becomes the baseline.
            self.session.interrupt(now);
        }
        if broken {
            self.session.observe(&[], now);
        } else if self.away {
            self.session.resume(new.last().cloned(), now);
        } else {
            self.session.observe(&new, now);
        }
        self.away = false;
        if let (Phase::Waiting(_), Some(step)) = (self.session.phase(), self.session.current()) {
            if self.auto_skip.contains(&step) {
                self.session.skip(now);
            }
        }
        match self.session.current() {
            Some(step) if self.player.as_ref().is_none_or(|p| p.name() != step.clip()) => {
                // Replacing the player drops the previous clip's frames and stops its decoder.
                let wake = ctx.clone();
                self.player = Some(clip::Player::start(step.clip(), self.pin_frame, move || wake.request_repaint()));
            }
            Some(_) => {}
            None => self.player = None,
        }
    }
}

impl App {
    pub(super) fn trainer_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let is_shot = self.shot.is_some();
        // What the service runs is the file on disk; before the first Save that is the built-in default.
        let config = self.model.saved().cloned().unwrap_or_default();
        let names = Names::from_config(&config);
        let label = |name: &str| config.modes.get(name).and_then(|m| m.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| name.to_string());
        let t = self.trainer.get_or_insert_with(|| Trainer::from_env(paths::os_env, is_shot));
        let snap = self.live.snapshot();
        t.advance(&ctx, &self.live, &snap, &config.default_mode);
        let source = self.live.source().clone();
        let now = t.now_ms();

        feed_status(ui, &snap.feed, &source);
        if let Some(problem) = snap.last_problem.as_ref().filter(|_| snap.rejected > 0) {
            text_row(ui, |ui| {
                dot(ui, WARNING);
                ui.label(meta(format!("{} lines from the feed were not understood. {problem}", snap.rejected)));
            });
        }
        let Some(step) = t.session.current() else {
            summary(ui, &mut t.session, &names, now);
            return;
        };
        let index = Step::ALL.iter().position(|s| *s == step).unwrap_or(0);
        let ticked = matches!(t.session.phase(), Phase::Ticked { .. });

        ui.horizontal(|ui| {
            ui.label(RichText::new(step.title()).size(SIZE_DISPLAY).strong());
            ui.label(meta(format!("Step {} of {}", index + 1, Step::ALL.len())));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| progress(ui, t.session.results(), Some(index)));
        });

        let wide = ui.available_width() >= SIDE_BY_SIDE;
        let clip_width = if wide { (ui.available_width() * 0.52).min(clip::SIZE[0] + 2.0 * SP_LG) } else { ui.available_width() };
        let body = |ui: &mut egui::Ui, t: &mut Trainer| {
            ui.label(RichText::new(step.instruction(&names)).size(SIZE_SECTION).color(TEXT));
            ui.label(meta(if ticked { "Got it. The next step starts in a moment." } else { "Watch the clip, then do the same with your pen. The step ticks itself when the pen reports it." }));
            for (color, hint) in hints(step, ticked, snap.latest.as_ref().filter(|_| matches!(snap.feed, Feed::Live | Feed::Replay { .. })), &config.default_mode, &names, t.session.session_request()) {
                text_row(ui, |ui| {
                    dot(ui, color);
                    ui.label(meta(hint));
                });
            }
            // Side by side the buttons close the column; stacked they come first, so they stay on screen.
            if wide {
                live_strip(ui, snap.latest.as_ref(), &snap.feed, &label);
            }
            ui.horizontal(|ui| {
                if button(ui, t.session.can_go_back(), "Back").clicked() {
                    t.session.back(now);
                }
                if button(ui, true, if ticked { "Next" } else { "Skip" }).clicked() {
                    t.session.skip(now);
                }
                if button(ui, true, "Restart").clicked() {
                    t.session.restart(now);
                }
            });
            if !wide {
                live_strip(ui, snap.latest.as_ref(), &snap.feed, &label);
            }
        };
        if wide {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(clip_width, 0.0), Layout::top_down(Align::Min), |ui| clip_card(ui, t.player.as_mut(), ticked));
                ui.vertical(|ui| body(ui, t));
            });
        } else {
            clip_card(ui, t.player.as_mut(), ticked);
            body(ui, t);
        }

        // Keep the clip moving and the tick's timer running.
        let next = t.player.as_ref().map_or(Duration::from_millis(250), |p| p.next_frame_in());
        ctx.request_repaint_after(if ticked { next.min(Duration::from_millis(50)) } else { next });
    }

    /// Called every frame: when the Trainer page is not the one showing, let go of its clip.
    pub(super) fn trainer_hidden(&mut self) {
        if let Some(t) = &mut self.trainer {
            if t.player.is_some() || !t.away {
                t.hide();
            }
        }
    }
}

/// One line on where the pen data comes from; a banner when there is none.
fn feed_status(ui: &mut egui::Ui, feed: &Feed, source: &live::Source) {
    match feed {
        Feed::Unavailable(why) => {
            banner(ui, WARNING, "Live pen feed not available", &format!("{why} You can still watch the clips and step through with Skip."), false);
        }
        Feed::Connecting => {
            text_row(ui, |ui| {
                dot(ui, TEXT_2);
                ui.label(meta("Connecting to the live pen feed."));
            });
        }
        Feed::Live => {
            text_row(ui, |ui| {
                dot(ui, FRESH);
                ui.label(meta("Live pen feed connected."));
            });
        }
        Feed::Replay { done } => {
            let file = match source {
                live::Source::Replay(p) | live::Source::Socket(p) => p.display().to_string(),
            };
            text_row(ui, |ui| {
                dot(ui, WARNING);
                ui.label(meta(format!("{} a recording, not this pen: {file} (FACET_LIVE_REPLAY).", if *done { "Finished playing" } else { "Playing" })));
            });
        }
    }
}

/// A row of small markers, one per step: passed, skipped, the one showing, still to come.
fn progress(ui: &mut egui::Ui, results: &[Option<Outcome>], current: Option<usize>) {
    ui.spacing_mut().item_spacing.x = 6.0;
    // Laid out right to left by the caller, so walk the steps backwards.
    for (i, result) in results.iter().enumerate().rev() {
        let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
        let p = ui.painter();
        let c = rect.center();
        let (fill, edge, mark, ink) = match (result, current == Some(i)) {
            (Some(Outcome::Passed), _) => (tint(FRESH), FRESH, "\u{2714}".to_string(), TEXT),
            (Some(Outcome::Skipped), _) => (ELEVATED, TEXT_2, "\u{2013}".to_string(), TEXT_2),
            (None, true) => (accent_soft(), ACCENT, (i + 1).to_string(), TEXT),
            (None, false) => (Color32::TRANSPARENT, SEPARATOR, (i + 1).to_string(), TEXT_2),
        };
        p.circle_filled(c, 13.0, fill);
        p.circle_stroke(c, 13.0, line(if current == Some(i) { 2.0 } else { 1.0 }, edge));
        p.text(c, Align2::CENTER_CENTER, mark, FontId::proportional(SIZE_META), ink);
    }
}

fn clip_card(ui: &mut egui::Ui, player: Option<&mut clip::Player>, ticked: bool) {
    card(ui, |ui| {
        let width = ui.available_width().min(clip::SIZE[0]);
        let (rect, _) = ui.allocate_exact_size(vec2(width, width * clip::SIZE[1] / clip::SIZE[0]), Sense::hover());
        let ctx = ui.ctx().clone();
        let p = ui.painter();
        p.rect_filled(rect, R_CONTROL, CANVAS);
        let mut problem = None;
        if let Some(player) = player {
            let texture = player.texture(&ctx).map(|t| t.id());
            problem = player.problem.clone();
            match texture {
                Some(id) => {
                    p.image(id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None if problem.is_none() => {
                    p.text(rect.center(), Align2::CENTER_CENTER, "Loading the clip", FontId::proportional(SIZE_BODY), TEXT_2);
                }
                None => {}
            }
        }
        if let Some(text) = &problem {
            p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(SIZE_BODY), WARNING);
        }
        p.rect_stroke(rect, R_CONTROL, line(1.0, if ticked { FRESH } else { SEPARATOR }), StrokeKind::Inside);
        if ticked {
            // The tick: a mark and a word, over the clip.
            let c = pos2(rect.right() - 74.0, rect.top() + 46.0);
            let pill = Rect::from_center_size(c, vec2(116.0, 48.0));
            p.rect_filled(pill, 24.0, CANVAS);
            p.rect_filled(pill, 24.0, tint(FRESH));
            p.rect_stroke(pill, 24.0, line(1.5, FRESH), StrokeKind::Inside);
            p.text(c, Align2::CENTER_CENTER, "\u{2714}  Got it", FontId::proportional(SIZE_SECTION), TEXT);
        }
    });
}

/// What the pen reports right now. Every state is a word next to its dot, never the dot alone.
fn live_strip(ui: &mut egui::Ui, latest: Option<&facet_core::PenLive>, feed: &Feed, label: &dyn Fn(&str) -> String) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            section(ui, "Your pen now");
            if !matches!(feed, Feed::Live | Feed::Replay { .. }) && latest.is_some() {
                ui.label(meta("(last known)"));
            }
        });
        let Some(l) = latest else {
            note(ui, match feed {
                Feed::Live | Feed::Replay { .. } => "Nothing received yet. Bring the pen near the screen.",
                Feed::Connecting | Feed::Unavailable(_) => "No pen data: the live feed is not connected.",
            });
            return;
        };
        ui.columns(2, |cols| {
            for (i, (label, on, yes, no)) in [
                ("In range", l.in_range, "yes", "no"),
                ("Touching", l.touching, "yes", "no"),
                ("Side button", l.side, "held", "up"),
                ("Eraser end", l.eraser, "down", "no"),
            ]
            .into_iter()
            .enumerate()
            {
                let ui = &mut cols[i % 2];
                text_row(ui, |ui| {
                    dot(ui, if on { ACCENT } else { TRACK });
                    ui.label(RichText::new(label).color(TEXT_2));
                    ui.label(RichText::new(if on { yes } else { no }).strong().color(if on { TEXT } else { TEXT_2 }));
                });
            }
        });
        text_row(ui, |ui| {
            ui.label(RichText::new("Pressure").color(TEXT_2));
            ui.label(RichText::new(format!("{:.0} %", l.pressure.clamp(0.0, 1.0) * 100.0)).strong());
        });
        bar(ui, l.pressure);
        kv(ui, "Last top-button gesture", match &l.last_top {
            Some(g) => format!("{} (number {})", service::gesture_title(g), l.top_seq),
            None => "None yet".to_string(),
        });
        kv(ui, "Top button", if l.top_connected { "connected" } else { "asleep: one click wakes it" });
        kv(ui, "Mode", if l.mode.is_empty() { "unknown".to_string() } else { label(&l.mode) });
    });
}

/// What stands between the user and this step's tick, said before they wonder: the wrong mode, a sleeping top
/// button, and what the gesture asked the desktop for.
fn hints(step: Step, ticked: bool, live: Option<&facet_core::PenLive>, home: &str, names: &Names, asked: Option<(Option<String>, Option<String>)>) -> Vec<(Color32, String)> {
    let mut out = vec![];
    if let Some(l) = live {
        if !ticked && step.away_from_home() && l.mode == home {
            out.push((WARNING, format!("The pen is in {}. Double-click the side button above the screen to switch to {} first.", names.home, names.other)));
        }
        if !ticked && step.top_button() && !l.top_connected {
            out.push((WARNING, "Top button: asleep. Click it once to wake the pen's Bluetooth link, then do the gesture.".to_string()));
        }
    }
    if step.top_button() {
        match asked {
            Some((Some(window), _)) => out.push((FRESH, format!("The pen service asked the desktop to open: {window}."))),
            Some((None, Some(command))) => out.push((FRESH, format!("The pen service asked the desktop to run: {command}."))),
            _ => {}
        }
    }
    out
}

fn summary(ui: &mut egui::Ui, session: &mut Session, names: &Names, now: u64) {
    let (passed, skipped) = (session.count(Outcome::Passed), session.count(Outcome::Skipped));
    ui.horizontal(|ui| {
        ui.label(RichText::new("Summary").size(SIZE_DISPLAY).strong());
        ui.label(meta(format!("{passed} of {} passed, {skipped} skipped", Step::ALL.len())));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| progress(ui, session.results(), None));
    });
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (step, result) in Step::ALL.iter().zip(session.results()) {
            let (color, word) = match result {
                Some(Outcome::Passed) => (FRESH, "\u{2714}  Passed"),
                Some(Outcome::Skipped) => (TEXT_2, "\u{2013}  Skipped"),
                None => (TEXT_2, "Not done"),
            };
            text_row(ui, |ui| {
                dot(ui, color);
                let (rect, _) = ui.allocate_exact_size(vec2(110.0, 20.0), Sense::hover());
                ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, word, FontId::proportional(SIZE_BODY), if *result == Some(Outcome::Passed) { TEXT } else { TEXT_2 });
                let (rect, _) = ui.allocate_exact_size(vec2(250.0, 20.0), Sense::hover());
                ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, step.title(), FontId::proportional(SIZE_BODY), TEXT);
                ui.label(meta(step.instruction(names)));
            });
        }
    });
    ui.horizontal(|ui| {
        if button(ui, true, "Back").clicked() {
            session.back(now);
        }
        if primary_button(ui, true, "Start again").clicked() {
            session.restart(now);
        }
        note(ui, if skipped > 0 { "Skipped steps were not checked. Start again to try them." } else { "Every step was seen in the live feed." });
    });
}
