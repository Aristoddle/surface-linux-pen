//! The Tuning page: the tip-feel curve you drag by its handles, a strip to draw on so the setting can be felt at
//! once, and every tuning value in a compact column with a "Default" for each. The curve is drawn from
//! `edit::pressure_curve` (= `Tuning::map_pressure`, what the service runs) and every edit goes through `edit`.
//! The pure helpers at the bottom hold the decisions and are unit-tested; the `App` methods only paint.

use super::*;
use eframe::egui::{pos2, vec2, Align2, Pos2, Rect, Shape, Stroke, UiBuilder};
use facet_core::PenLive;
use std::ops::RangeInclusive;

/// Below this width the strip goes under the plot instead of beside it.
const SIDE_BY_SIDE: f32 = 640.0;
/// Room above the plot for the ceiling handle and its label, and below for the floor handle and its label.
const TOP_ROOM: f32 = 34.0;
const BOTTOM_ROOM: f32 = 36.0;
/// The handle shapes are drawn this big; the part you can grab is a full touch target.
const HANDLE: f32 = 9.0;
const LABEL_W: f32 = 200.0;

impl App {
    pub(super) fn pressure_page(&mut self, ui: &mut egui::Ui) {
        // The live dot needs repaints from the feed. `update` stores false for this page before it draws; set it
        // back for the frame (the worker reads it when the next line arrives).
        self.live_shown.store(true, Ordering::Relaxed);
        let view = self.pen_view();
        let level = live_level(view.live.as_ref());
        let t = &mut self.model.draft.tuning;

        card(ui, |ui| {
            section(ui, "Tip feel");
            note(ui, "How hard you press against what apps receive. Drag floor, ceiling and feel, then draw in the box to try it.");
            let w = ui.available_width();
            let wide = w >= SIDE_BY_SIDE;
            let plot_w = if wide { (w * 0.58).floor() } else { w };
            let plot_h = (plot_w * 0.5).clamp(170.0, 260.0);
            let block_h = TOP_ROOM + plot_h + BOTTOM_ROOM;
            let strip_h = if wide { block_h } else { 220.0 };
            let (block, _) = ui.allocate_exact_size(vec2(w, if wide { block_h } else { block_h + SP_LG + strip_h }), Sense::hover());
            let plot = Rect::from_min_size(pos2(block.left(), block.top() + TOP_ROOM), vec2(plot_w, plot_h));
            let strip = if wide {
                Rect::from_min_max(pos2(block.left() + plot_w + SP_XL, block.top()), block.right_bottom())
            } else {
                Rect::from_min_max(pos2(block.left(), block.bottom() - strip_h), block.right_bottom())
            };
            curve_plot(ui, plot, t, level);
            scribble(ui, strip, view.live.as_ref());
            note(ui, match (&view.live, level) {
                (Some(_), Some(p)) => format!("Live: apps receive {p:.2} right now (the cyan dot and line)."),
                (Some(_), None) => "Live: touch the screen with the tip and the cyan dot shows what apps receive.".to_string(),
                (None, _) => format!("No live dot: {}", view.feed_problem.as_deref().unwrap_or("the live feed is not connected.")),
            });
            ui.add_space(SP_MD);
            for f in [Field::Floor, Field::Ceiling, Field::Feel] {
                value_row(ui, t, f);
            }
        });

        card(ui, |ui| {
            section(ui, "Scroll and drag");
            for f in [Field::Scroll, Field::Zoom, Field::DragThreshold] {
                value_row(ui, t, f);
            }
            ui.horizontal(|ui| {
                label_cell(ui, "Scroll direction", if t.natural_scroll { "the page follows the pen" } else { "pen down scrolls down, like a wheel" });
                if chip(ui, t.natural_scroll, "Natural").clicked() {
                    t.natural_scroll = true;
                }
                if chip(ui, !t.natural_scroll, "Wheel").clicked() {
                    t.natural_scroll = false;
                }
                if button(ui, t.natural_scroll != Tuning::default().natural_scroll, "Default").clicked() {
                    t.natural_scroll = Tuning::default().natural_scroll;
                }
            });
        });

        ui.horizontal(|ui| {
            let defaults = Tuning::default();
            if button(ui, *t != defaults, "All to defaults").clicked() {
                *t = defaults;
            }
            note(ui, "Changes the draft only. Nothing is written until you Save.");
        });
    }
}

// ---------- painting ----------

/// The plot: raw pressure in on x, what apps receive on y, a faint grid, the curve, and three handles.
fn curve_plot(ui: &mut egui::Ui, plot: Rect, t: &mut Tuning, level: Option<f32>) {
    let at = |x: f32, y: f32| pos2(plot.left() + x * plot.width(), plot.bottom() - y * plot.height());
    let unit = |p: Pos2| [((p.x - plot.left()) / plot.width()).clamp(0.0, 1.0), ((plot.bottom() - p.y) / plot.height()).clamp(0.0, 1.0)];

    // The handles first, so this frame's drag is in the picture painted below.
    let mut active = None;
    for h in [Handle::Floor, Handle::Ceiling, Handle::Feel] {
        let c = handle_at(t, h);
        let resp = ui.interact(Rect::from_center_size(at(c[0], c[1]), vec2(TARGET, TARGET)), ui.id().with(("pressure-handle", h)), Sense::drag());
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                drag_handle(t, h, unit(p));
            }
        }
        if resp.dragged() || resp.is_pointer_button_down_on() {
            active = Some(h);
        }
    }

    let p = ui.painter();
    p.rect_filled(plot, 0.0, CANVAS);
    for i in 0..=10 {
        let v = i as f32 / 10.0;
        let grid = line(1.0, if i % 5 == 0 { SEPARATOR } else { SURFACE });
        p.line_segment([at(v, 0.0), at(v, 1.0)], grid);
        p.line_segment([at(0.0, v), at(1.0, v)], grid);
    }
    p.rect_stroke(plot, 0.0, line(1.0, SEPARATOR), egui::StrokeKind::Inside);
    // The pen untouched: raw pressure straight through.
    p.extend(Shape::dashed_line(&[at(0.0, 0.0), at(1.0, 1.0)], line(1.0, TRACK), 6.0, 5.0));
    for x in [t.pressure_floor as f32, t.pressure_ceiling as f32] {
        p.line_segment([at(x, 0.0), at(x, 1.0)], line(1.0, TRACK));
    }
    let curve: Vec<Pos2> = plot_curve(t, 97).into_iter().map(|[x, y]| at(x, y)).collect();
    p.add(Shape::line(curve, line(2.5, ACCENT)));

    // The feed carries only the pressure after the curve (`PenLive::pressure`), not the raw value: the dot sits on
    // the "apps receive" axis and its line runs across. Where that line meets the curve is how hard you press.
    if let Some(y) = level {
        p.line_segment([at(0.0, y), at(1.0, y)], line(1.0, ACCENT));
        p.circle_filled(at(0.0, y), 6.0, ACCENT);
    }

    let small = FontId::proportional(SIZE_META);
    p.text(plot.left_top() + vec2(8.0, 6.0), Align2::LEFT_TOP, "apps receive", small.clone(), TEXT_2);
    p.text(plot.right_bottom() + vec2(-8.0, -6.0), Align2::RIGHT_BOTTOM, "you press", small.clone(), TEXT_2);
    for h in [Handle::Floor, Handle::Ceiling, Handle::Feel] {
        let c = at(handle_at(t, h)[0], handle_at(t, h)[1]);
        let on = active == Some(h);
        let (fill, stroke) = if on { (ACCENT, line(1.5, ACCENT)) } else { (ELEVATED, line(1.5, TEXT)) };
        let s = HANDLE;
        let (shape_pts, label_pos, align) = match h {
            // Floor: a triangle standing on the bottom edge, pointing up into the plot.
            Handle::Floor => (vec![c + vec2(0.0, -s), c + vec2(s, s * 0.6), c + vec2(-s, s * 0.6)], c + vec2(0.0, s + 6.0), Align2::CENTER_TOP),
            // Ceiling: a triangle hanging from the top edge, pointing down.
            Handle::Ceiling => (vec![c + vec2(0.0, s), c + vec2(s, -s * 0.6), c + vec2(-s, -s * 0.6)], c + vec2(0.0, -s - 4.0), Align2::CENTER_BOTTOM),
            // Feel: a diamond on the curve, halfway between floor and ceiling.
            Handle::Feel => (vec![c + vec2(0.0, -s), c + vec2(s, 0.0), c + vec2(0.0, s), c + vec2(-s, 0.0)], c + vec2(s + 6.0, 0.0), Align2::LEFT_CENTER),
        };
        p.add(Shape::convex_polygon(shape_pts, fill, stroke));
        p.text(label_pos, align, h.word(), FontId::proportional(SIZE_META), if on { ACCENT } else { TEXT });
    }
}

/// A blank box to draw in. Stroke width follows the pressure; "Clear" empties it.
fn scribble(ui: &mut egui::Ui, rect: Rect, live: Option<&PenLive>) {
    let id = ui.id().with("pressure-scribble");
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), TARGET));
    let pad = Rect::from_min_max(pos2(rect.left(), header.bottom() + 8.0), rect.max);
    let mut s: Scribble = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();

    ui.painter().text(pos2(header.left(), header.center().y), Align2::LEFT_CENTER, "Try it", FontId::proportional(SIZE_BODY), TEXT);
    let clear = Rect::from_min_max(pos2(header.right() - 96.0, header.top()), header.max);
    // A child Ui: `ui.put` would move this Ui's cursor back up to the button and the rows below would overlap.
    let mut child = ui.new_child(UiBuilder::new().max_rect(clear).layout(Layout::centered_and_justified(egui::Direction::LeftToRight)));
    if child.add(egui::Button::new("Clear").min_size(vec2(TARGET, TARGET))).clicked() {
        s = Scribble::default();
    }

    let resp = ui.interact(pad, id.with("pad"), Sense::drag());
    // A pen that egui sees as a touch device can carry a force; egui-winit on Wayland sends a tablet pen as a
    // plain pointer, so the usual source is the live feed. Both are the pressure after the curve.
    let force = ui.input(|i| i.events.iter().rev().find_map(|e| if let egui::Event::Touch { force: Some(f), .. } = e { Some(*f) } else { None }));
    if resp.drag_started() {
        s.strokes.push(Vec::new());
    }
    if resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos().filter(|p| pad.contains(*p)) {
            let (pressure, from) = pick_pressure(force, live_level(live));
            s.from = from;
            s.push(pos, pressure);
        }
    }

    let p = ui.painter().with_clip_rect(pad);
    p.rect_filled(pad, 0.0, CANVAS);
    p.rect_stroke(pad, 0.0, line(1.0, if resp.dragged() { ACCENT } else { SEPARATOR }), egui::StrokeKind::Inside);
    for stroke in &s.strokes {
        for w in stroke.windows(2) {
            let width = stroke_width((w[0].2 + w[1].2) / 2.0);
            p.line_segment([pos2(w[0].0, w[0].1), pos2(w[1].0, w[1].1)], Stroke::new(width, TEXT));
        }
        // Round the joints and the ends: a disc at every sample.
        for &(x, y, pr) in stroke {
            p.circle_filled(pos2(x, y), stroke_width(pr) / 2.0, TEXT);
        }
    }
    let hint = match s.from {
        _ if s.strokes.is_empty() => "Draw here. Light to firm.",
        PressureFrom::Touch => "Width from the pressure egui reports.",
        PressureFrom::Feed => "Width from the live feed's pressure.",
        PressureFrom::None => "No pressure reached this window: fixed width.",
    };
    p.text(pad.left_bottom() + vec2(8.0, -6.0), Align2::LEFT_BOTTOM, hint, FontId::proportional(SIZE_META), TEXT_2);
    ui.data_mut(|d| d.insert_temp(id, s));
}

/// One compact row: name and what it does, − slider +, and "Default".
fn value_row(ui: &mut egui::Ui, t: &mut Tuning, f: Field) {
    ui.horizontal(|ui| {
        label_cell(ui, f.title(), f.sub());
        // What is left after the two step buttons, the value box ("0.16" about 70, "12.5 mm" about 105) and
        // "Default" (about 90).
        let value_w = if f.unit().is_empty() { 70.0 } else { 105.0 };
        let rest = ui.available_width() - 2.0 * TARGET - value_w - 90.0 - 4.0 * SP_MD;
        ui.spacing_mut().slider_width = rest.clamp(120.0, 340.0);
        if stepped_f64(ui, f.slot(t), f.range(), f.step(), f.unit()) {
            f.settle(t);
        }
        if button(ui, !f.is_default(t), "Default").clicked() {
            f.reset(t);
        }
    });
}

fn label_cell(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.allocate_ui_with_layout(vec2(LABEL_W, TARGET), Layout::top_down(Align::Min), |ui| {
        ui.set_width(LABEL_W);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(two_line(title, sub));
    });
}

// ---------- decisions (tested below) ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Handle {
    Floor,
    Ceiling,
    Feel,
}

impl Handle {
    fn word(self) -> &'static str {
        match self {
            Handle::Floor => "floor",
            Handle::Ceiling => "ceiling",
            Handle::Feel => "feel",
        }
    }
}

const GAMMA_MIN: f64 = 0.2;
const GAMMA_MAX: f64 = 5.0;
const GAMMA_STEP: f64 = 0.05;

/// The curve as drawn: `points` samples of (raw in, apps receive), both 0..=1. It is `edit::pressure_curve`.
fn plot_curve(t: &Tuning, points: usize) -> Vec<[f32; 2]> {
    edit::pressure_curve(t, points)
}

/// Where a handle sits in plot units (x raw, y received). Feel sits on the curve halfway between floor and
/// ceiling, where the curve gives 0.5^gamma.
fn handle_at(t: &Tuning, h: Handle) -> [f32; 2] {
    match h {
        Handle::Floor => [t.pressure_floor as f32, 0.0],
        Handle::Ceiling => [t.pressure_ceiling as f32, 1.0],
        Handle::Feel => [((t.pressure_floor + t.pressure_ceiling) / 2.0) as f32, 0.5f64.powf(t.pressure_gamma) as f32],
    }
}

/// A handle was dragged to `to` (plot units). Floor and ceiling move along x and keep their gap through
/// `edit::settle_pressure`; feel moves along y and sets the gamma that puts the curve's midpoint there.
fn drag_handle(t: &mut Tuning, h: Handle, to: [f32; 2]) {
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    match h {
        Handle::Floor => {
            t.pressure_floor = r2((to[0] as f64).clamp(*Field::Floor.range().start(), *Field::Floor.range().end()));
            edit::settle_pressure(t, PressureEnd::Floor);
        }
        Handle::Ceiling => {
            t.pressure_ceiling = r2((to[0] as f64).clamp(*Field::Ceiling.range().start(), *Field::Ceiling.range().end()));
            edit::settle_pressure(t, PressureEnd::Ceiling);
        }
        Handle::Feel => t.pressure_gamma = gamma_for_mid(to[1] as f64),
    }
}

/// The gamma whose curve passes through `y` halfway between floor and ceiling (0.5^gamma = y), on the 0.05 grid.
fn gamma_for_mid(y: f64) -> f64 {
    let y = y.clamp(0.5f64.powf(GAMMA_MAX), 0.5f64.powf(GAMMA_MIN));
    let g = y.ln() / 0.5f64.ln();
    (((g / GAMMA_STEP).round() * GAMMA_STEP) * 100.0).round() / 100.0
}

/// The pressure apps receive right now, from the feed: Some only while the pen is on the screen.
fn live_level(live: Option<&PenLive>) -> Option<f32> {
    live.filter(|l| l.touching).map(|l| l.pressure.clamp(0.0, 1.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PressureFrom {
    Touch,
    Feed,
    #[default]
    None,
}

/// What sets the stroke width: a force egui reports, else the live feed, else nothing (a fixed width).
fn pick_pressure(touch_force: Option<f32>, feed: Option<f32>) -> (Option<f32>, PressureFrom) {
    match (touch_force, feed) {
        (Some(f), _) => (Some(f.clamp(0.0, 1.0)), PressureFrom::Touch),
        (None, Some(f)) => (Some(f.clamp(0.0, 1.0)), PressureFrom::Feed),
        (None, None) => (None, PressureFrom::None),
    }
}

const WIDTH_MIN: f32 = 1.0;
const WIDTH_MAX: f32 = 16.0;
const WIDTH_FIXED: f32 = 4.0;

/// Stroke width in points for a pressure (negative = none known).
fn stroke_width(pressure: f32) -> f32 {
    if pressure < 0.0 {
        WIDTH_FIXED
    } else {
        WIDTH_MIN + (WIDTH_MAX - WIDTH_MIN) * pressure.clamp(0.0, 1.0)
    }
}

/// Keeps the box cheap to paint: the oldest strokes go first past this many samples.
const SCRIBBLE_CAP: usize = 6000;

#[derive(Debug, Clone, Default)]
struct Scribble {
    /// Strokes of (x, y, pressure); pressure -1 = none known.
    strokes: Vec<Vec<(f32, f32, f32)>>,
    from: PressureFrom,
}

impl Scribble {
    fn push(&mut self, pos: Pos2, pressure: Option<f32>) {
        if self.strokes.is_empty() {
            self.strokes.push(Vec::new());
        }
        let last = self.strokes.last_mut().expect("one stroke");
        // A still pen sends the same point every frame: keep the newest pressure, not another sample.
        match last.last_mut() {
            Some(prev) if prev.0 == pos.x && prev.1 == pos.y => prev.2 = pressure.unwrap_or(-1.0),
            _ => last.push((pos.x, pos.y, pressure.unwrap_or(-1.0))),
        }
        while self.strokes.iter().map(Vec::len).sum::<usize>() > SCRIBBLE_CAP && self.strokes.len() > 1 {
            self.strokes.remove(0);
        }
        if let Some(only) = self.strokes.first_mut().filter(|s| s.len() > SCRIBBLE_CAP) {
            only.drain(..only.len() - SCRIBBLE_CAP);
        }
    }
}

/// One value in the compact column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Floor,
    Ceiling,
    Feel,
    Scroll,
    Zoom,
    DragThreshold,
}

impl Field {
    fn title(self) -> &'static str {
        match self {
            Field::Floor => "Floor",
            Field::Ceiling => "Ceiling",
            Field::Feel => "Feel",
            Field::Scroll => "Scroll speed",
            Field::Zoom => "Zoom speed",
            Field::DragThreshold => "Drag threshold",
        }
    }
    fn sub(self) -> &'static str {
        match self {
            Field::Floor => "raw pressure that becomes 0",
            Field::Ceiling => "raw pressure that is full",
            Field::Feel => "1 straight, lower softer",
            Field::Scroll => "travel per wheel step",
            Field::Zoom => "travel per zoom step",
            Field::DragThreshold => "less is a right click",
        }
    }
    /// The ranges and steps the old Tuning page offered.
    fn range(self) -> RangeInclusive<f64> {
        match self {
            Field::Floor => 0.0..=0.94,
            Field::Ceiling => 0.06..=1.0,
            Field::Feel => GAMMA_MIN..=GAMMA_MAX,
            Field::Scroll => 0.5..=20.0,
            Field::Zoom => 0.5..=40.0,
            Field::DragThreshold => 0.0..=10.0,
        }
    }
    fn step(self) -> f64 {
        match self {
            Field::Floor | Field::Ceiling => 0.01,
            Field::Feel => GAMMA_STEP,
            Field::Scroll | Field::Zoom | Field::DragThreshold => 0.1,
        }
    }
    fn unit(self) -> &'static str {
        match self {
            Field::Floor | Field::Ceiling | Field::Feel => "",
            Field::Scroll | Field::Zoom | Field::DragThreshold => " mm",
        }
    }
    fn slot(self, t: &mut Tuning) -> &mut f64 {
        match self {
            Field::Floor => &mut t.pressure_floor,
            Field::Ceiling => &mut t.pressure_ceiling,
            Field::Feel => &mut t.pressure_gamma,
            Field::Scroll => &mut t.scroll_mm_per_detent,
            Field::Zoom => &mut t.zoom_mm_per_detent,
            Field::DragThreshold => &mut t.drag_threshold_mm,
        }
    }
    fn is_default(self, t: &Tuning) -> bool {
        let mut t = t.clone();
        *self.slot(&mut t) == *self.slot(&mut Tuning::default())
    }
    /// After the slider moved this value: floor and ceiling keep their gap by stopping the end that moved.
    fn settle(self, t: &mut Tuning) {
        match self {
            Field::Floor => edit::settle_pressure(t, PressureEnd::Floor),
            Field::Ceiling => edit::settle_pressure(t, PressureEnd::Ceiling),
            _ => {}
        }
    }
    /// "Default": this value goes back to its default. When that would close the floor–ceiling gap, the other
    /// end makes room (the value asked for always lands).
    fn reset(self, t: &mut Tuning) {
        *self.slot(t) = *self.slot(&mut Tuning::default());
        match self {
            Field::Floor => edit::settle_pressure(t, PressureEnd::Ceiling),
            Field::Ceiling => edit::settle_pressure(t, PressureEnd::Floor),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use facet_core::Config;

    const MAX: i32 = 4096;

    fn tunings() -> [Tuning; 3] {
        [
            Tuning::default(),
            Tuning { pressure_floor: 0.05, pressure_ceiling: 0.95, pressure_gamma: 0.5, ..Tuning::default() },
            Tuning { pressure_floor: 0.30, pressure_ceiling: 0.60, pressure_gamma: 2.5, ..Tuning::default() },
        ]
    }

    #[test]
    fn the_drawn_curve_is_map_pressure_at_eleven_inputs() {
        for t in tunings() {
            let drawn = plot_curve(&t, 11);
            assert_eq!(drawn.len(), 11);
            for (i, [x, y]) in drawn.into_iter().enumerate() {
                let raw = (i as f64 / 10.0 * MAX as f64).round() as i32;
                assert_eq!(x, raw as f32 / MAX as f32, "input {i}");
                let want = t.map_pressure(raw, MAX) as f32 / MAX as f32;
                // map_pressure reports 1 (of 4096) for the lightest contact; the picture draws that as 0.
                assert!((y - want).abs() <= 1.0 / MAX as f32, "tuning {t:?} input {i}: drawn {y}, service {want}");
            }
        }
    }

    #[test]
    fn floor_and_ceiling_handles_keep_their_gap_and_land_on_hundredths() {
        let mut t = Tuning::default();
        drag_handle(&mut t, Handle::Floor, [0.333, 0.7]);
        assert_eq!(t.pressure_floor, 0.33);
        drag_handle(&mut t, Handle::Floor, [0.99, 0.0]);
        assert_eq!(t.pressure_floor, 0.74, "stops 0.06 under the ceiling");
        assert_eq!(t.pressure_ceiling, 0.80, "the ceiling stays put");
        drag_handle(&mut t, Handle::Ceiling, [0.0, 1.0]);
        assert_eq!(t.pressure_ceiling, 0.80, "stops 0.06 over the floor");
        drag_handle(&mut t, Handle::Floor, [0.0, 0.0]);
        drag_handle(&mut t, Handle::Ceiling, [1.0, 1.0]);
        assert_eq!((t.pressure_floor, t.pressure_ceiling), (0.0, 1.0));
        // every handle position gives a config facet-core accepts
        for f in 0..=100 {
            for c in (0..=100).step_by(7) {
                let mut t = Tuning::default();
                drag_handle(&mut t, Handle::Floor, [f as f32 / 100.0, 0.0]);
                drag_handle(&mut t, Handle::Ceiling, [c as f32 / 100.0, 1.0]);
                assert!(Config { tuning: t.clone(), ..Config::default() }.validate().is_ok(), "{t:?}");
            }
        }
    }

    #[test]
    fn the_feel_handle_sits_on_the_curve_and_dragging_it_sets_gamma() {
        for t in tunings() {
            let [x, y] = handle_at(&t, Handle::Feel);
            let raw = (x as f64 * MAX as f64).round() as i32;
            let on_curve = t.map_pressure(raw, MAX) as f32 / MAX as f32;
            assert!((y - on_curve).abs() < 0.002, "{t:?}: handle {y}, curve {on_curve}");
        }
        // a handle where it already is changes nothing, across the whole grid
        for i in 4..=100 {
            let g = i as f64 * GAMMA_STEP;
            let mut t = Tuning { pressure_gamma: g, ..Tuning::default() };
            let at = handle_at(&t, Handle::Feel);
            drag_handle(&mut t, Handle::Feel, at);
            assert!((t.pressure_gamma - g).abs() < 1e-9, "gamma {g} became {}", t.pressure_gamma);
        }
        assert_eq!(gamma_for_mid(0.5), 1.0);
        assert_eq!(gamma_for_mid(0.0), GAMMA_MAX, "dragged to the bottom: the firmest offered");
        assert_eq!(gamma_for_mid(1.0), GAMMA_MIN, "dragged to the top: the softest offered");
        assert!(gamma_for_mid(0.8) < 1.0 && gamma_for_mid(0.2) > 1.0, "up is softer, down is firmer");
    }

    #[test]
    fn default_puts_that_value_back_and_the_other_end_makes_room() {
        let mut t = Tuning { pressure_floor: 0.02, pressure_ceiling: 0.12, ..Tuning::default() };
        Field::Floor.reset(&mut t);
        assert_eq!((t.pressure_floor, t.pressure_ceiling), (0.16, 0.22));
        let mut t = Tuning { pressure_floor: 0.90, pressure_ceiling: 1.0, ..Tuning::default() };
        Field::Ceiling.reset(&mut t);
        assert_eq!((t.pressure_floor, t.pressure_ceiling), (0.74, 0.80));
        let mut t = Tuning { scroll_mm_per_detent: 9.0, pressure_gamma: 3.0, ..Tuning::default() };
        assert!(!Field::Scroll.is_default(&t) && !Field::Feel.is_default(&t) && Field::Zoom.is_default(&t));
        Field::Scroll.reset(&mut t);
        Field::Feel.reset(&mut t);
        assert_eq!(t, Tuning::default());
        // the slider path stops the end that moved, like the old page
        let mut t = Tuning { pressure_floor: 0.79, ..Tuning::default() };
        Field::Floor.settle(&mut t);
        assert_eq!(t.pressure_floor, 0.74);
    }

    #[test]
    fn the_live_level_is_the_shaped_pressure_and_only_while_touching() {
        let on = PenLive { touching: true, pressure: 0.42, ..Default::default() };
        assert_eq!(live_level(Some(&on)), Some(0.42));
        assert_eq!(live_level(Some(&PenLive { touching: false, ..on.clone() })), None);
        assert_eq!(live_level(Some(&PenLive { pressure: 1.7, ..on.clone() })), Some(1.0));
        assert_eq!(live_level(None), None);
    }

    #[test]
    fn stroke_width_follows_pressure_from_the_best_source() {
        assert_eq!(pick_pressure(Some(0.3), Some(0.9)), (Some(0.3), PressureFrom::Touch));
        assert_eq!(pick_pressure(None, Some(0.9)), (Some(0.9), PressureFrom::Feed));
        assert_eq!(pick_pressure(None, None), (None, PressureFrom::None));
        assert_eq!(stroke_width(0.0), WIDTH_MIN);
        assert_eq!(stroke_width(1.0), WIDTH_MAX);
        assert!(stroke_width(0.6) > stroke_width(0.3));
        assert_eq!(stroke_width(-1.0), WIDTH_FIXED);

        let mut s = Scribble::default();
        s.push(pos2(1.0, 1.0), Some(0.2));
        s.push(pos2(1.0, 1.0), Some(0.5));
        assert_eq!(s.strokes, vec![vec![(1.0, 1.0, 0.5)]], "a still pen updates its pressure, adds no sample");
        s.push(pos2(2.0, 1.0), None);
        assert_eq!(s.strokes[0][1].2, -1.0);
        for i in 0..SCRIBBLE_CAP + 10 {
            s.push(pos2(i as f32, 5.0), Some(0.5));
        }
        assert_eq!(s.strokes.iter().map(Vec::len).sum::<usize>(), SCRIBBLE_CAP, "capped");
    }
}
