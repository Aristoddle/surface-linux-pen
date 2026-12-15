//! The Pen page, which is the pen panel a top double-click opens: the service switch, the pen picture with its
//! four hotspots lit from the live feed, a Click | Nav switch that follows the pen, and the panel for the tapped
//! part with its bindings editor. Rendering only: states come from `control`, words and highlights from `pen`,
//! edits go through `edit`.

use super::*;
use crate::control::{State, Verb};
use crate::pen::PenView;
use eframe::egui::{pos2, vec2, Align2, Pos2, Rect, Shape, StrokeKind};

const SWITCH: egui::Vec2 = vec2(84.0, TARGET);
const CALLOUT: egui::Vec2 = vec2(290.0, 62.0);
/// How long the tail stays lit after a top-button gesture arrives.
const TOP_FLASH: Duration = Duration::from_millis(900);
const PICTURE_HEIGHT: f32 = 268.0;
const PICTURE_MAX: f32 = 430.0;
/// Pen body colours: matte greys from the Midnight Ink ramp, a step lighter than the cards so the pen reads.
const BODY: Color32 = Color32::from_rgb(0x3A, 0x41, 0x54);
const BODY_EDGE: Color32 = Color32::from_rgb(0x55, 0x5E, 0x75);
const BODY_DARK: Color32 = Color32::from_rgb(0x2B, 0x30, 0x40);

impl App {
    pub(super) fn pen_page(&mut self, ui: &mut egui::Ui) {
        self.service_card(ui);
        let view = self.pen_view();
        // Follow the pen: when its mode changes, drop the mode picked by hand.
        let pen_mode = view.mode_name().map(str::to_string);
        if pen_mode != self.pen_mode_seen {
            if self.pen_mode_seen.is_some() {
                self.pen_mode = None;
            }
            self.pen_mode_seen = pen_mode.clone();
        }
        // A top-button gesture is over by the time it is reported: light the tail for a moment.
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
        self.picture_card(ui, &view, &shown, flashing);
        self.hotspot_panel(ui, &view, &shown);
    }

    fn service_card(&mut self, ui: &mut egui::Ui) {
        let control = self.control.snapshot();
        let state = control.state();
        // A fixed (fake) state looks like the real thing; its requests go nowhere.
        let toggle = control.toggle_verb();
        let status = self.service.status().cloned();
        let live = self.service.running();
        let mut ask: Option<Verb> = None;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                if switch(ui, control.switch_on(), toggle.is_some(), &state).clicked() {
                    ask = toggle;
                }
                let (word_rect, _) = ui.allocate_exact_size(vec2(34.0, TARGET), Sense::hover());
                ui.painter().text(word_rect.left_center(), Align2::LEFT_CENTER, state.switch_word(), FontId::proportional(SIZE_SECTION), if toggle.is_some() { TEXT } else { TEXT_2 });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, control.can_restart(), "Restart").clicked() {
                        ask = Some(Verb::Restart);
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        text_row(ui, |ui| {
                            dot(ui, state_color(&state));
                            ui.label(RichText::new(state.headline()).size(SIZE_SECTION).strong().color(TEXT));
                            if self.fake_service {
                                ui.label(meta("Fixed state from FACET_FAKE_SERVICE: nothing is asked of systemd and the switch does nothing."));
                            }
                        });
                        ui.label(meta(control.detail(&self.service)));
                    });
                });
            });
            if let Some(st) = &status {
                text_row(ui, |ui| {
                    for (title, dev, hint) in [("Stylus", &st.stylus, "screen digitizer not found"), ("Top button", &st.top_button, "pen asleep or out of range")] {
                        let (color, state, detail) = device_state(Some(dev), hint);
                        dot(ui, if live { color } else { TEXT_2 });
                        ui.label(RichText::new(format!("{title} \u{00B7} {state}")).color(if live { TEXT } else { TEXT_2 }));
                        ui.label(meta(detail));
                        ui.add_space(SP_LG);
                    }
                    if !live {
                        ui.label(meta("(last known)"));
                    }
                });
            }
            if let Some((verb, text)) = control.error() {
                // systemctl's own words, unedited.
                banner(ui, DANGER, &format!("systemctl {} did not work. The switch shows what systemd reports.", verb.word()), text, true);
            }
        });
        if let Some(verb) = ask {
            self.control.request(verb);
        }
    }

    fn picture_card(&mut self, ui: &mut egui::Ui, view: &PenView, shown: &str, flashing: bool) {
        let shown_label = self.model.display_label(shown);
        let labels: Vec<(String, String)> = self.model.mode_names().iter().map(|n| (n.clone(), self.model.display_label(n))).collect();
        let mut tapped = None;
        // What is left of the page below the service card.
        let room = ui.available_height();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section(ui, "Your pen");
                ui.add_space(SP_MD);
                for (name, label) in &labels {
                    if chip(ui, name == shown, label).clicked() {
                        self.pen_mode = Some(name.clone());
                    }
                }
                ui.label(meta(match &view.mode {
                    Some((name, _)) if name == shown && view.current() => format!("The pen is in {shown_label}. Tap a part to change what it does."),
                    Some((_, label)) if view.current() => format!("The pen is in {label}. Tap a part to change what it does in {shown_label}."),
                    _ => format!("Tap a part to change what it does in {shown_label}."),
                }));
            });
            // With no panel open the picture takes the room the panel would use.
            let height = if self.hotspot.is_some() { PICTURE_HEIGHT } else { (room - 190.0).clamp(PICTURE_HEIGHT, PICTURE_MAX) };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let geo = Geometry::new(rect);
            draw_pen(ui.painter(), &geo, view, self.hotspot, flashing);
            {
                // Labels are placed by hand inside the picture; a child keeps them from moving the card's cursor.
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect));
                for h in Hotspot::ALL {
                    // The part itself is a target too (the tail is the top button; the eraser has its label).
                    if let Some(part) = geo.part(h) {
                        let id = ui.id().with(("pen-part", h.title()));
                        if ui.interact(part, id, Sense::click()).clicked() {
                            tapped = Some(h);
                        }
                    }
                    let selected = self.hotspot == Some(h);
                    let lit = view.lit(h) || (h == Hotspot::Top && flashing);
                    leader(ui.painter(), &geo, h, selected || lit);
                    let label = egui::Button::new(two_line(h.title(), &pen::summary(&self.model, shown, h)))
                        .fill(if selected || lit { accent_soft() } else { ELEVATED })
                        .stroke(line(if selected || lit { 1.5 } else { 1.0 }, if selected || lit { ACCENT } else { SEPARATOR }));
                    if ui.put(geo.callout(h), label).clicked() {
                        tapped = Some(h);
                    }
                }
            }
            live_strip(ui, view, matches!(self.live.source(), live::Source::Replay(_)));
            for rule in pen::rules(&self.model) {
                text_row(ui, |ui| {
                    dot(ui, ACCENT);
                    ui.label(meta(rule));
                });
            }
        });
        if let Some(h) = tapped {
            // Tapping the open part again closes its panel.
            self.hotspot = if self.hotspot == Some(h) { None } else { Some(h) };
        }
    }

    fn hotspot_panel(&mut self, ui: &mut egui::Ui, view: &PenView, shown: &str) {
        let Some(h) = self.hotspot else { return };
        let name = shown.to_string();
        let shown_label = self.model.display_label(&name);
        let is_default = self.model.is_default(&name);
        let default_label = self.model.display_label(&self.model.draft.default_mode);
        let labels: Vec<(String, String)> = self.model.mode_names().iter().map(|n| (n.clone(), self.model.display_label(n))).collect();
        let mut close = false;
        let Some(mode) = self.model.draft.modes.get_mut(&name) else { return };
        let cx = bindings::Binding { mode_name: &name, is_default, default_label: &default_label, labels: &labels };
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section(ui, &format!("{} in {shown_label}", h.title()));
                ui.label(meta("A draft until you Save. Each gesture can do any mix of the four actions; they fire together."));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, true, "Close").clicked() {
                        close = true;
                    }
                });
            });
            match h {
                Hotspot::Tip | Hotspot::Eraser => drag_editor(ui, mode, h),
                Hotspot::Side => {
                    drag_editor(ui, mode, h);
                    ui.add_space(SP_MD);
                    note(ui, "Two quick side clicks while the pen hovers:");
                    bindings::binding_editor(ui, mode, Gesture::SideDouble, &cx);
                    side_double_cost(ui, mode);
                }
                Hotspot::Top => {
                    text_row(ui, |ui| {
                        ui.label(meta("Needs the pen's Bluetooth link. The pen decides single, double or hold itself and reports once, after you let go."));
                        if let Some((awake, words)) = view.top_link() {
                            dot(ui, if awake { FRESH } else { WARNING });
                            ui.label(RichText::new(words).size(SIZE_META).color(TEXT));
                        }
                    });
                    for g in h.gestures() {
                        ui.add_space(SP_MD);
                        bindings::binding_editor(ui, mode, *g, &cx);
                    }
                }
            }
        });
        if close {
            self.hotspot = None;
        }
    }
}

/// Under the picture: is the live feed connected, what the pen is doing, pressure, and the top button's link.
fn live_strip(ui: &mut egui::Ui, view: &PenView, recording: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        match (&view.live, &view.feed_problem) {
            (Some(l), _) => {
                dot(ui, FRESH);
                let doing = match (l.in_range, l.touching, l.eraser) {
                    (false, ..) => "pen away from the screen",
                    (true, false, false) => "hovering",
                    (true, false, true) => "eraser end hovering",
                    (true, true, false) => "tip on the screen",
                    (true, true, true) => "eraser end on the screen",
                };
                let source = if recording { "Recording (FACET_LIVE_REPLAY)" } else { "Live" };
                let side = if l.side { ", side button held" } else { "" };
                ui.label(RichText::new(format!("{source} \u{00B7} {doing}{side}")).color(TEXT));
                ui.add_space(SP_LG);
                let pressure = view.pressure().unwrap_or(0.0);
                ui.label(meta("Pressure"));
                let (rect, _) = ui.allocate_exact_size(vec2(180.0, 20.0), Sense::hover());
                let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 10.0));
                ui.painter().rect_filled(track, 5.0, TRACK);
                let mut fill = track;
                fill.set_width(track.width() * pressure);
                ui.painter().rect_filled(fill, 5.0, ACCENT);
                ui.label(meta(format!("{:.0} %", pressure * 100.0)));
            }
            (None, problem) => {
                dot(ui, TEXT_2);
                ui.label(meta(match (view.connected, problem) {
                    (true, _) => "Live feed connected. Nothing from the pen yet: bring it near the screen.".to_string(),
                    (false, Some(why)) => format!("Live pen state is not shown. {why}"),
                    (false, None) => "Live pen state is not shown.".to_string(),
                }));
            }
        }
        if let Some((awake, words)) = view.top_link() {
            ui.add_space(SP_LG);
            dot(ui, if awake { FRESH } else { WARNING });
            ui.label(RichText::new(words).color(TEXT));
        }
    });
}

fn state_color(state: &State) -> Color32 {
    match state {
        State::On => FRESH,
        State::Starting | State::Stopping => WARNING,
        State::Failed(_) => DANGER,
        State::Off | State::Checking | State::Unavailable(_) => TEXT_2,
    }
}

/// The one large on/off control. The knob sits where systemd says the service is.
fn switch(ui: &mut egui::Ui, on: bool, enabled: bool, state: &State) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(SWITCH, if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, state.headline()));
    let busy = matches!(state, State::Starting | State::Stopping);
    let (fill, edge, knob) = match (on, enabled || busy) {
        (true, true) => (accent_soft(), ACCENT, ACCENT),
        (false, true) => (TRACK, BODY_EDGE, TEXT),
        (_, false) => (SURFACE, SEPARATOR, SEPARATOR),
    };
    let p = ui.painter();
    let radius = rect.height() / 2.0;
    p.rect_filled(rect, radius, fill);
    p.rect_stroke(rect, radius, line(1.5, edge), StrokeKind::Inside);
    let x = if on { rect.right() - radius } else { rect.left() + radius };
    p.circle_filled(pos2(x, rect.center().y), radius - 7.0, knob);
    response
}

/// Where everything in the picture sits. Tip on the left, tail (eraser and top button) on the right.
struct Geometry {
    rect: Rect,
    /// Tip point and tail end, on the pen's centre line.
    x0: f32,
    x1: f32,
    cy: f32,
    /// Half the barrel's thickness.
    half: f32,
    cone: f32,
    cap: f32,
}

impl Geometry {
    fn new(rect: Rect) -> Geometry {
        let len = (rect.width() * 0.66).clamp(420.0, 940.0);
        let cx = rect.center().x;
        Geometry { rect, x0: cx - len / 2.0, x1: cx + len / 2.0, cy: rect.center().y, half: 28.0 * (rect.height() / PICTURE_HEIGHT).clamp(1.0, 1.4), cone: len * 0.09, cap: len * 0.075 }
    }

    fn len(&self) -> f32 {
        self.x1 - self.x0
    }

    fn side_button(&self) -> Rect {
        Rect::from_min_max(pos2(self.x0 + self.len() * 0.20, self.cy - self.half * 0.54), pos2(self.x0 + self.len() * 0.40, self.cy - self.half * 0.10))
    }

    fn cap_rect(&self) -> Rect {
        Rect::from_min_max(pos2(self.x1 - self.cap, self.cy - self.half), pos2(self.x1, self.cy + self.half))
    }

    /// The point on the pen a part's label points at.
    fn anchor(&self, h: Hotspot) -> Pos2 {
        match h {
            Hotspot::Tip => pos2(self.x0 + self.cone * 0.45, self.cy + self.half * 0.45),
            Hotspot::Side => pos2(self.side_button().center().x, self.side_button().top()),
            Hotspot::Eraser => pos2(self.x1 - self.cap * 0.55, self.cy + self.half),
            Hotspot::Top => pos2(self.x1 - self.cap * 0.30, self.cy - self.half),
        }
    }

    /// Labels sit above (side, top button) or below (tip, eraser) the pen, centred on their anchor where they fit.
    fn callout(&self, h: Hotspot) -> Rect {
        let above = matches!(h, Hotspot::Side | Hotspot::Top);
        let x = match h {
            // Keep the two tail labels and the two front labels apart whatever the width.
            Hotspot::Tip => self.x0 + self.cone - CALLOUT.x * 0.5,
            Hotspot::Eraser | Hotspot::Top => self.x1 - self.cap - CALLOUT.x * 0.5,
            Hotspot::Side => self.anchor(h).x - CALLOUT.x * 0.5,
        }
        .clamp(self.rect.left(), self.rect.right() - CALLOUT.x);
        let y = if above { self.rect.top() + 6.0 } else { self.rect.bottom() - CALLOUT.y - 6.0 };
        Rect::from_min_size(pos2(x, y), CALLOUT)
    }

    /// The tappable area on the pen itself, at least 44 px each way. The tail belongs to the top button.
    fn part(&self, h: Hotspot) -> Option<Rect> {
        let grow = |r: Rect| Rect::from_center_size(r.center(), vec2(r.width().max(TARGET), r.height().max(TARGET)));
        match h {
            Hotspot::Tip => Some(grow(Rect::from_min_max(pos2(self.x0, self.cy - self.half), pos2(self.x0 + self.cone, self.cy + self.half)))),
            Hotspot::Side => Some(grow(self.side_button())),
            Hotspot::Top => Some(grow(self.cap_rect())),
            Hotspot::Eraser => None,
        }
    }
}

fn leader(p: &egui::Painter, geo: &Geometry, h: Hotspot, selected: bool) {
    let a = geo.anchor(h);
    let c = geo.callout(h);
    let end = if c.center().y < a.y { pos2(a.x.clamp(c.left() + 16.0, c.right() - 16.0), c.bottom()) } else { pos2(a.x.clamp(c.left() + 16.0, c.right() - 16.0), c.top()) };
    let color = if selected { ACCENT } else { TEXT_2 };
    p.line_segment([a, end], line(if selected { 1.5 } else { 1.0 }, color));
    p.circle_filled(a, 5.0, CANVAS);
    p.circle_stroke(a, 5.0, line(1.5, color));
}

fn draw_pen(p: &egui::Painter, g: &Geometry, view: &PenView, selected: Option<Hotspot>, top_flash: bool) {
    let (x0, x1, cy, half) = (g.x0, g.x1, g.cy, g.half);
    let edge = |h: Hotspot| if selected == Some(h) { line(2.0, ACCENT) } else { line(1.0, BODY_EDGE) };
    let barrel = Rect::from_min_max(pos2(x0 + g.cone, cy - half), pos2(x1 - g.cap, cy + half));

    // Barrel, with a soft light along the top.
    p.rect_filled(barrel, 3.0, BODY);
    p.rect_stroke(barrel, 3.0, line(1.0, BODY_EDGE), StrokeKind::Inside);
    p.line_segment([pos2(barrel.left() + 6.0, cy - half + 6.0), pos2(barrel.right() - 6.0, cy - half + 6.0)], line(2.0, Color32::from_white_alpha(22)));

    // Tip: a cone with a darker nib.
    let nib = g.cone * 0.26;
    let at = |x: f32| half * ((x - x0) / g.cone);
    p.add(Shape::convex_polygon(vec![pos2(x0 + nib, cy - at(x0 + nib)), pos2(x0 + g.cone, cy - half), pos2(x0 + g.cone, cy + half), pos2(x0 + nib, cy + at(x0 + nib))], BODY_DARK, edge(Hotspot::Tip)));
    let tip_fill = if view.lit(Hotspot::Tip) { ACCENT } else { TEXT_2 };
    p.add(Shape::convex_polygon(vec![pos2(x0, cy), pos2(x0 + nib, cy - at(x0 + nib)), pos2(x0 + nib, cy + at(x0 + nib))], tip_fill, line(1.0, BODY_EDGE)));

    // Side button: the long flat key near the tip.
    let side = g.side_button();
    p.rect_filled(side, 5.0, if view.lit(Hotspot::Side) { ACCENT } else { BODY_DARK });
    p.rect_stroke(side, 5.0, edge(Hotspot::Side), StrokeKind::Outside);

    // Clip, ring and the tail: the tail is the eraser and, pressed, the top button.
    let clip = Rect::from_min_max(pos2(x1 - g.cap - g.len() * 0.24, cy - half - 11.0), pos2(x1 - g.cap - 4.0, cy - half - 4.0));
    p.rect_filled(clip, 3.0, BODY_EDGE);
    p.rect_filled(Rect::from_min_max(pos2(clip.right() - 10.0, clip.top()), pos2(clip.right(), cy - half)), 2.0, BODY_EDGE);
    let cap = g.cap_rect();
    let tail_selected = matches!(selected, Some(Hotspot::Top | Hotspot::Eraser));
    let r = egui::CornerRadius { nw: 2, sw: 2, ne: 14, se: 14 };
    p.rect_filled(cap, r, if view.lit(Hotspot::Eraser) || top_flash { ACCENT } else { BODY_EDGE });
    p.rect_stroke(cap, r, if tail_selected { line(2.0, ACCENT) } else { line(1.0, TEXT_2) }, StrokeKind::Inside);
    p.rect_filled(Rect::from_min_max(pos2(cap.left() - 5.0, cy - half), pos2(cap.left(), cy + half)), 0.0, BODY_DARK);

    // The mode the pen is in, written on the barrel, and the last top-button gesture by the tail.
    let quiet = if view.current() { TEXT } else { TEXT_2 };
    p.text(pos2(x0 + g.len() * 0.56, cy + 8.0), Align2::CENTER_CENTER, view.mode_line(), FontId::proportional(SIZE_BODY), quiet);
    if let Some(text) = view.last_top_line() {
        let a = g.anchor(Hotspot::Top);
        let at = pos2(a.x + 18.0, (g.callout(Hotspot::Top).bottom() + a.y) / 2.0);
        p.circle_filled(pos2(at.x, at.y), 4.0, if view.current() { FRESH } else { TEXT_2 });
        p.text(pos2(at.x + 10.0, at.y), Align2::LEFT_CENTER, text, FontId::proportional(SIZE_META), quiet);
    }
    // From the live feed: a ring at the end that is near the screen, growing with pressure.
    if let Some(end) = view.hovering() {
        let x = if end == Hotspot::Eraser { x1 } else { x0 };
        p.circle_stroke(pos2(x, cy), 8.0 + 14.0 * view.pressure().unwrap_or(0.0), line(1.5, ACCENT));
    }
}
