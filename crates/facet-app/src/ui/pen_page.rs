//! The Pen page, which is the pen panel a top double-click opens. The pen itself is the page: a rendered picture
//! with one label per part saying what that part does in the shown mode, joined to the part by a thin line. A part
//! is tinted flat cyan while it is in use or near the screen (from the live feed), or selected. Tapping a part or its label opens that part's settings in a
//! panel on the right; the pen stays in view. Rendering only: states come from `control`, words from `pen`, the
//! picture from `hero`, edits go through `edit`.

use super::*;
use crate::control::{State, Verb};
use crate::hero;
use crate::pen::PenView;
use eframe::egui::{pos2, vec2, Align2, Pos2, Rect, StrokeKind, UiBuilder};

const SWITCH: egui::Vec2 = vec2(60.0, 32.0);
/// How long the top end stays lit after a top-button gesture arrives.
const TOP_FLASH: Duration = Duration::from_millis(900);
const PANEL_W: f32 = 452.0;
const LABEL_W: f32 = 240.0;
/// The stage is laid out wide from this width up.
const WIDE: f32 = 780.0;
/// Room kept above the picture for the eraser end's label.
const HEADROOM: f32 = 58.0;
/// How far a label stands off its part.
const REACH: f32 = 30.0;
const LABEL_PAD: f32 = 14.0;
const ROW_H: f32 = 25.0;
/// Width of the "when" column in a label ("Single", "Double", "Touch").
const WHEN_W: f32 = 56.0;
/// The flat tint over a part: in use, near the screen or selected; and under the mouse.
const TINT_ON: f32 = 0.6;
const TINT_HOVER: f32 = 0.3;

/// How a part is drawn this frame.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Plain,
    Hover,
    On,
}

impl App {
    pub(super) fn pen_page(&mut self, ui: &mut egui::Ui) {
        let view = self.pen_view();
        // Follow the pen: when its mode changes, drop the mode picked by hand.
        let pen_mode = view.mode_name().map(str::to_string);
        if pen_mode != self.pen_mode_seen {
            if self.pen_mode_seen.is_some() {
                self.pen_mode = None;
            }
            self.pen_mode_seen = pen_mode.clone();
        }
        // A top-button gesture is over by the time it is reported: light the top end for a moment.
        let seq = view.live.as_ref().map(|l| l.top_seq);
        if let (Some(now), Some(before)) = (seq, self.top_seen) {
            if now > before {
                self.top_flash = Some(Instant::now());
            }
        }
        self.top_seen = seq;
        let flashing = self.top_flash.is_some_and(|t| t.elapsed() < TOP_FLASH);
        if flashing {
            ui.ctx().request_repaint_after(TOP_FLASH);
        }
        let shown = pen::shown_mode(&self.model, self.pen_mode.as_deref(), pen_mode.as_deref());

        self.top_row(ui, &view, &shown);
        ui.add_space(SP_MD);
        let room = ui.available_rect_before_wrap();
        let (whole, _) = ui.allocate_exact_size(vec2(room.width(), room.height().max(430.0)), Sense::hover());
        let panel_w = PANEL_W.min(whole.width() * 0.5);
        let right = if self.hotspot.is_some() { whole.right() - panel_w - SP_XL } else { whole.right() };
        let stage = Rect::from_min_max(whole.min, pos2(right, whole.bottom()));
        self.stage(ui, stage, &view, &shown, flashing);
        if self.hotspot.is_some() {
            self.part_panel(ui, Rect::from_min_max(pos2(whole.right() - panel_w, whole.top()), whole.max), &view, &shown);
        }
    }

    /// Mode tabs on the left (a green dot marks the mode the pen is in), the service switch on the right.
    fn top_row(&mut self, ui: &mut egui::Ui, view: &PenView, shown: &str) {
        let control = self.control.snapshot();
        let state = control.state();
        // A fixed (fake) state looks like the real thing; its requests go nowhere.
        let toggle = control.toggle_verb();
        let labels: Vec<(String, String)> = self.model.mode_names().iter().map(|n| (n.clone(), self.model.display_label(n))).collect();
        let mut ask: Option<Verb> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (name, label) in &labels {
                let here = view.current() && view.mode_name() == Some(name.as_str());
                if tab(ui, name == shown, here, label, SIZE_SECTION).clicked() {
                    self.pen_mode = Some(name.clone());
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = SP_MD;
                let hint = if self.fake_service { "Fixed state from FACET_FAKE_SERVICE: the switch does nothing.".to_string() } else { control.detail(&self.service) };
                if switch(ui, control.switch_on(), toggle.is_some(), &state).on_hover_text(hint).clicked() {
                    ask = toggle;
                }
                ui.label(RichText::new(format!("Pen service {}", state.switch_word().to_lowercase())).color(TEXT_2)).on_hover_text(state.headline());
                dot(ui, state_color(&state));
                if matches!(state, State::Failed(_)) && button(ui, control.can_restart(), "Restart").clicked() {
                    ask = Some(Verb::Restart);
                }
                ui.add_space(SP_MD);
                let boot_verb = control.boot_toggle_verb();
                let mut at_boot = control.boot().unwrap_or(false);
                let boot_hint = match control.boot() {
                    Some(true) => "The pen service starts every time the computer starts. Changing this asks for an admin password.",
                    Some(false) => "The pen service stays off after a restart until you switch it on. Changing this asks for an admin password.",
                    None => "Not known yet whether the pen service starts at boot.",
                };
                if ui.add_enabled(boot_verb.is_some(), egui::Checkbox::new(&mut at_boot, "Start at boot")).on_hover_text(boot_hint).clicked() {
                    ask = boot_verb;
                }
            });
        });
        if let Some((verb, text)) = control.error() {
            // systemctl's own words, unedited.
            banner(ui, DANGER, &format!("systemctl {} did not work. The switch shows what systemd reports.", verb.word()), text, true);
        }
        if let Some(verb) = ask {
            self.control.request(verb);
        }
    }

    /// The picture, its four labels and the live readout.
    fn stage(&mut self, ui: &mut egui::Ui, stage: Rect, view: &PenView, shown: &str, flashing: bool) {
        let textures = hero::get(ui.ctx());
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(stage));
        let count = Hotspot::ALL.len();
        let rows: Vec<Vec<(&'static str, String)>> = Hotspot::ALL.iter().map(|h| pen::chip_rows(&self.model, shown, *h)).collect();
        let height = |i: usize| LABEL_PAD * 2.0 + 20.0 + ROW_H * rows[i].len() as f32;
        // Wide: the labels sit in the two empty corners the slanted pen leaves (tip and side button above it on
        // the left, top button below it on the right, eraser end above its end), each joined to its part.
        // Narrow (a panel is open): the pen on top, the labels in a grid under it, no lines.
        let wide = stage.width() >= WIDE;
        let (picture, label_rects): (Rect, [Rect; 4]) = if wide {
            let room = Rect::from_min_max(pos2(stage.left(), stage.top() + HEADROOM), pos2(stage.right(), stage.bottom() - 8.0));
            let picture = hero::fit(room);
            let picture = picture.translate(vec2(0.0, room.top() - picture.top()));
            let part = |i: usize| hero::part_box(picture, i);
            let above = |i: usize, left: f32| {
                let bottom = (part(i).top() - REACH).max(stage.top() + height(i));
                Rect::from_min_max(pos2(left, bottom - height(i)), pos2(left + LABEL_W, bottom))
            };
            let tip = above(0, picture.left().max(stage.left()));
            let side = above(1, (hero::anchor(picture, 1).x - LABEL_W / 2.0).max(tip.right() + SP_MD));
            let eraser_left = (hero::anchor(picture, 2).x - LABEL_W / 2.0).min(stage.right() - LABEL_W);
            let eraser = Rect::from_min_size(pos2(eraser_left, stage.top()), vec2(LABEL_W, height(2)));
            let top_left = picture.right().min(stage.right()) - LABEL_W;
            let top = Rect::from_min_size(pos2(top_left, part(3).bottom() + REACH), vec2(LABEL_W, height(3)));
            (picture, [tip, side, eraser, top])
        } else {
            let picture = hero::fit(Rect::from_min_size(stage.min, vec2(stage.width(), stage.width() / hero::ASPECT)));
            let w = (stage.width() - SP_MD) / 2.0;
            let row2 = picture.bottom() + SP_LG + height(0).max(height(1)) + SP_MD;
            let at = |col: usize, y: f32, i: usize| Rect::from_min_size(pos2(stage.left() + (w + SP_MD) * col as f32, y), vec2(w, height(i)));
            (picture, [at(0, picture.bottom() + SP_LG, 0), at(1, picture.bottom() + SP_LG, 1), at(0, row2, 2), at(1, row2, 3)])
        };
        let label_rect = |i: usize| label_rects[i];

        // Input first, so this frame's paint already shows it.
        let mut tapped = None;
        let mut hovered = None;
        for (i, h) in Hotspot::ALL.iter().enumerate() {
            let on_label = ui.interact(label_rect(i), ui.id().with(("pen-label", i)), Sense::click());
            on_label.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, self.hotspot == Some(*h), format!("{}: {}", h.title(), pen::summary(&self.model, shown, *h))));
            let part = hero::part_box(picture, i);
            let part = Rect::from_center_size(part.center(), vec2(part.width().max(TARGET), part.height().max(TARGET)));
            let on_part = ui.interact(part, ui.id().with(("pen-part", i)), Sense::click());
            if on_label.clicked() || on_part.clicked() {
                tapped = Some(*h);
            }
            if on_label.hovered() || on_part.hovered() {
                hovered = Some(*h);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }

        let p = ui.painter().clone();
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(textures.base.id(), picture, whole, Color32::WHITE);
        let mut marks = [Mark::Plain; 4];
        for (i, h) in Hotspot::ALL.iter().enumerate() {
            let lit = view.lit(*h) || (*h == Hotspot::Top && flashing);
            // The end that is near the screen counts as in use: it is the end about to touch.
            marks[i] = if lit || view.hovering() == Some(*h) || self.hotspot == Some(*h) {
                Mark::On
            } else if hovered == Some(*h) {
                Mark::Hover
            } else {
                Mark::Plain
            };
            let strength = match marks[i] {
                Mark::On => TINT_ON,
                Mark::Hover => TINT_HOVER,
                Mark::Plain => continue,
            };
            p.image(textures.parts[i].id(), picture, whole, ACCENT.gamma_multiply(strength));
        }

        // Leader lines: straight where the label is over or under its part, one elbow where it is not.
        for i in 0..count {
            let rect = label_rect(i);
            let to = hero::anchor(picture, i);
            let on = marks[i] != Mark::Plain;
            let color = if on { ACCENT } else { TEXT_2.gamma_multiply(0.55) };
            if wide {
                let stroke = line(if on { 1.5 } else { 1.0 }, color);
                let edge = if rect.center().y < to.y { rect.bottom() } else { rect.top() };
                let from = pos2(to.x.clamp(rect.left() + 18.0, rect.right() - 18.0), edge);
                if (from.x - to.x).abs() < 0.5 {
                    p.line_segment([from, to], stroke);
                } else {
                    let turn = (edge + to.y) / 2.0;
                    p.line_segment([from, pos2(from.x, turn)], stroke);
                    p.line_segment([pos2(from.x, turn), pos2(to.x, turn)], stroke);
                    p.line_segment([pos2(to.x, turn), to], stroke);
                }
            }
            if wide || on {
                p.circle_filled(to, 4.5, CANVAS);
                p.circle_stroke(to, 4.5, line(1.5, color));
            }
            if marks[i] == Mark::On {
                p.circle_filled(to, 2.0, ACCENT);
            }
        }

        for (i, h) in Hotspot::ALL.iter().enumerate() {
            let asleep = (*h == Hotspot::Top).then(|| view.top_link()).flatten().is_some_and(|(awake, _)| !awake);
            paint_label(&p, label_rect(i), h.title(), asleep.then_some("asleep"), &rows[i], marks[i]);
        }

        let recording = matches!(self.live.source(), live::Source::Replay(_));
        // The readout goes under the middle of the pen, where the slant leaves room; in the narrow layout, under the labels.
        let labels_bottom = (0..count).map(|i| label_rect(i).bottom()).fold(picture.bottom(), f32::max);
        if wide {
            live_readout(&p, pos2(picture.left() + picture.width() * 0.30, picture.bottom() + 4.0), view, recording);
        } else if stage.bottom() - labels_bottom > 96.0 {
            live_readout(&p, pos2(stage.left(), labels_bottom + 88.0), view, recording);
        }
        if let Some(h) = tapped {
            // Tapping the open part again closes its panel.
            self.hotspot = if self.hotspot == Some(h) { None } else { Some(h) };
        }
    }

    /// The settings of the part that was tapped, for the shown mode.
    fn part_panel(&mut self, ui: &mut egui::Ui, rect: Rect, view: &PenView, shown: &str) {
        let Some(h) = self.hotspot else { return };
        let name = shown.to_string();
        let shown_label = self.model.display_label(&name);
        let is_default = self.model.is_default(&name);
        let default_label = self.model.display_label(&self.model.draft.default_mode);
        let labels: Vec<(String, String)> = self.model.mode_names().iter().map(|n| (n.clone(), self.model.display_label(n))).collect();
        let rules = pen::rules(&self.model);
        let mut close = false;
        let Some(mode) = self.model.draft.modes.get_mut(&name) else { return };
        let cx = bindings::Binding { mode_name: &name, is_default, default_label: &default_label, labels: &labels };
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        egui::Frame::new().fill(SURFACE).stroke(line(1.0, SEPARATOR)).corner_radius(R_CARD).inner_margin(Margin::same(SP_LG as i8)).show(&mut ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(rect.height() - SP_LG * 2.0 - 2.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(meta(format!("In {shown_label}")));
                    section(ui, h.title());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, true, "Done").clicked() {
                        close = true;
                    }
                });
            });
            ui.add(egui::Separator::default().spacing(SP_MD));
            egui::ScrollArea::vertical().id_salt("pen-part-panel").max_height(rect.height() - 150.0).auto_shrink([false, true]).show(ui, |ui| {
                match h {
                    Hotspot::Tip | Hotspot::Eraser => drag_editor(ui, mode, h),
                    Hotspot::Side => {
                        drag_editor(ui, mode, h);
                        ui.add(egui::Separator::default().spacing(SP_LG));
                        bindings::binding_editor(ui, mode, Gesture::SideDouble, &cx);
                        side_double_cost(ui, mode);
                    }
                    Hotspot::Top => {
                        // One gesture at a time: three editors at once is a wall.
                        let id = egui::Id::new("pen-top-gesture");
                        let gestures = h.gestures();
                        let mut picked: usize = ui.data(|d| d.get_temp(id)).unwrap_or(1).min(gestures.len() - 1);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for (i, g) in gestures.iter().enumerate() {
                                if tab(ui, i == picked, false, g.short(), SIZE_BODY).clicked() {
                                    picked = i;
                                }
                            }
                        });
                        ui.data_mut(|d| d.insert_temp(id, picked));
                        bindings::binding_editor(ui, mode, gestures[picked], &cx);
                        ui.add_space(SP_MD);
                        if let Some((awake, words)) = view.top_link() {
                            text_row(ui, |ui| {
                                dot(ui, if awake { FRESH } else { WARNING });
                                ui.label(meta(words));
                            });
                        }
                        if let Some(last) = view.last_top_line() {
                            note(ui, last);
                        }
                    }
                }
                if h != Hotspot::Eraser {
                    for rule in rules.iter().filter(|r| (h == Hotspot::Top) == r.contains("hold")) {
                        ui.add_space(4.0);
                        note(ui, rule.as_str());
                    }
                }
            });
        });
        if close {
            self.hotspot = None;
        }
    }
}

/// A text tab: brighter when selected, with an accent underline. `here` adds the green dot for "the pen is in this".
fn tab(ui: &mut egui::Ui, selected: bool, here: bool, label: &str, size: f32) -> egui::Response {
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), FontId::proportional(size), if selected { TEXT } else { TEXT_2 }));
    let lead = if here { 14.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + lead + SP_LG * 2.0, TARGET), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, label));
    let p = ui.painter();
    let x = rect.left() + SP_LG;
    if here {
        p.circle_filled(pos2(x + 4.0, rect.center().y), 4.0, FRESH);
    }
    let text_h = galley.size().y;
    p.galley(pos2(x + lead, rect.center().y - text_h / 2.0), galley, TEXT);
    if selected {
        p.line_segment([pos2(x, rect.bottom() - 4.0), pos2(rect.right() - SP_LG, rect.bottom() - 4.0)], line(2.5, ACCENT));
    } else if response.hovered() {
        p.line_segment([pos2(x, rect.bottom() - 4.0), pos2(rect.right() - SP_LG, rect.bottom() - 4.0)], line(1.0, SEPARATOR));
    }
    response
}

/// One part's label: its name small on top, then a row per thing it does (when, what). A cyan outline when its
/// part is marked: thick for in use or selected, thin under the mouse.
fn paint_label(p: &egui::Painter, rect: Rect, title: &str, state: Option<&str>, rows: &[(&'static str, String)], mark: Mark) {
    p.rect_filled(rect, R_CARD, SURFACE);
    let edge = match mark {
        Mark::On => line(2.0, ACCENT),
        Mark::Hover => line(1.0, ACCENT),
        Mark::Plain => line(1.0, SEPARATOR),
    };
    p.rect_stroke(rect, R_CARD, edge, StrokeKind::Inside);
    let left = rect.left() + LABEL_PAD;
    let mut y = rect.top() + LABEL_PAD;
    p.text(pos2(left, y), Align2::LEFT_TOP, title.to_uppercase(), FontId::proportional(11.5), if mark == Mark::On { ACCENT } else { TEXT_2 });
    if let Some(state) = state {
        p.text(pos2(rect.right() - LABEL_PAD, y), Align2::RIGHT_TOP, state, FontId::proportional(11.5), WARNING);
    }
    y += 20.0;
    for (when, what) in rows {
        p.text(pos2(left, y + ROW_H / 2.0), Align2::LEFT_CENTER, *when, FontId::proportional(SIZE_META), TEXT_2);
        let room = rect.right() - LABEL_PAD - left - WHEN_W;
        let mut job = LayoutJob::simple_singleline(what.clone(), FontId::proportional(SIZE_BODY), TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let galley = p.layout_job(job);
        let h = galley.size().y;
        p.galley(pos2(left + WHEN_W, y + (ROW_H - h) / 2.0), galley, TEXT);
        y += ROW_H;
    }
}

/// What the pen is doing now and how hard it presses, in words. `at` is the block's bottom-left corner.
fn live_readout(p: &egui::Painter, at: Pos2, view: &PenView, recording: bool) {
    const W: f32 = 230.0;
    let left = at.x;
    let Some(l) = &view.live else {
        let words = match (view.current(), view.connected, &view.feed_problem) {
            (false, ..) => view.mode_line(),
            (true, true, _) => "Bring the pen near the screen".to_string(),
            (true, false, Some(why)) => why.clone(),
            (true, false, None) => "Live pen state is not shown".to_string(),
        };
        let galley = p.layout(words, FontId::proportional(SIZE_META), TEXT_2, W);
        let h = galley.size().y;
        p.galley(pos2(left, at.y - h - 4.0), galley, TEXT_2);
        return;
    };
    let doing = match (l.in_range, l.touching, l.eraser, l.side) {
        (false, ..) => "Pen away",
        (true, false, false, false) => "Hovering",
        (true, false, false, true) => "Hovering, side held",
        (true, false, true, _) => "Eraser end hovering",
        (true, true, false, false) => "Tip down",
        (true, true, false, true) => "Tip down, side held",
        (true, true, true, _) => "Eraser end down",
    };
    let y = at.y - 58.0;
    p.circle_filled(pos2(left + 5.0, y + 9.0), 4.0, if l.in_range { FRESH } else { TEXT_2 });
    p.text(pos2(left + 18.0, y + 9.0), Align2::LEFT_CENTER, if recording { format!("{doing} (recording)") } else { doing.to_string() }, FontId::proportional(SIZE_BODY), TEXT);
    let track = Rect::from_min_size(pos2(left, y + 28.0), vec2(W, 6.0));
    p.rect_filled(track, 3.0, TRACK);
    let mut fill = track;
    fill.set_width(track.width() * view.pressure().unwrap_or(0.0));
    p.rect_filled(fill, 3.0, ACCENT);
    p.text(pos2(track.left(), track.bottom() + 6.0), Align2::LEFT_TOP, "light", FontId::proportional(11.5), TEXT_2);
    p.text(pos2(track.right(), track.bottom() + 6.0), Align2::RIGHT_TOP, "hard", FontId::proportional(11.5), TEXT_2);
}

fn state_color(state: &State) -> Color32 {
    match state {
        State::On => FRESH,
        State::Starting | State::Stopping => WARNING,
        State::Failed(_) => DANGER,
        State::Off | State::Checking | State::Unavailable(_) => TEXT_2,
    }
}

/// The service's on/off control. The knob sits where systemd says the service is.
fn switch(ui: &mut egui::Ui, on: bool, enabled: bool, state: &State) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(SWITCH.x, TARGET), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, state.headline()));
    let rect = Rect::from_center_size(rect.center(), SWITCH);
    let busy = matches!(state, State::Starting | State::Stopping);
    let (fill, edge, knob) = match (on, enabled || busy) {
        (true, true) => (accent_soft(), ACCENT, ACCENT),
        (false, true) => (TRACK, TEXT_2, TEXT),
        (_, false) => (SURFACE, SEPARATOR, SEPARATOR),
    };
    let p = ui.painter();
    let radius = rect.height() / 2.0;
    p.rect_filled(rect, radius, fill);
    p.rect_stroke(rect, radius, line(1.5, edge), StrokeKind::Inside);
    let x = if on { rect.right() - radius } else { rect.left() + radius };
    p.circle_filled(pos2(x, rect.center().y), radius - 6.0, knob);
    response
}
