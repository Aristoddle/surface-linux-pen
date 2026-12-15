//! The pen pipeline as a pure function: raw stylus frames and top-button gestures in, output actions out.
//! `facetd` does only I/O around it (read evdev, write uinput), so every behaviour here is unit-testable.
//!
//! Three jobs:
//! 1. Tool settling. The digitizer's pen/eraser bit flickers while the pen hovers near the edge of its range
//!    (measured 2026-12-14: 18 flips in 3 s, about 45 ms apart, never during contact). The desktop gets one settled
//!    tool: a hover switch must hold for 80 ms, a proximity-out for 120 ms, and the tool is frozen during contact.
//! 2. Side-button gestures: drag (scroll/zoom), tap, and a hover double-click that switches mode.
//! 3. Modes, driven by the side double-click and the top button's three gestures.

use crate::config::{Config, DragAction, Trigger};

// Linux input codes (linux/input-event-codes.h). Kept here so the core has no evdev dependency.
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;
pub const SYN_REPORT: u16 = 0;
pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_PRESSURE: u16 = 0x18;
pub const BTN_TOOL_PEN: u16 = 0x140;
pub const BTN_TOOL_RUBBER: u16 = 0x141;
pub const BTN_TOUCH: u16 = 0x14a;
pub const BTN_STYLUS: u16 = 0x14b;

/// Hi-res wheel units per detent (REL_WHEEL_HI_RES convention).
pub const HI_RES_PER_DETENT: f64 = 120.0;
/// A pen<->eraser change in hover must persist this long before the desktop sees it.
pub const TOOL_SWITCH_HOLD_MS: u64 = 80;
/// Proximity-out must persist this long (bridges dropouts at the edge of hover range).
pub const PROX_OUT_HOLD_MS: u64 = 120;
/// A hover side press no longer than this is a "click" for double-click purposes.
pub const SIDE_CLICK_MAX_MS: u64 = 350;
/// The second click must start within this long after the first one ended.
pub const SIDE_DOUBLE_GAP_MS: u64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raw {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

impl Raw {
    pub const fn new(kind: u16, code: u16, value: i32) -> Raw {
        Raw { kind, code, value }
    }
    pub const fn syn() -> Raw {
        Raw::new(EV_SYN, SYN_REPORT, 0)
    }
}

/// The three gestures the Surface Pen's top button reports (measured 2026-12-14: Super+F20 / F19 / F18).
/// The pen classifies them itself and reports each once, after release: there is no "top is down" state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Top {
    Single,
    Double,
    Hold,
}

impl Top {
    pub fn name(self) -> &'static str {
        match self {
            Top::Single => "top_single",
            Top::Double => "top_double",
            Top::Hold => "top_hold",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// One frame for the cloned stylus, ending in SYN_REPORT.
    Stylus(Vec<Raw>),
    /// Hi-res wheel units; `ctrl` = hold Ctrl for this wheel step (zoom).
    Wheel { v: i32, h: i32, ctrl: bool },
    /// Put the desktop's pointer at this stylus position (same units/ranges as the stylus) before wheeling.
    /// Desktops deliver wheel events to the surface under the POINTER, not under the pen: without this, a pen
    /// scroll lands wherever the mouse cursor was parked (Joe 2026-12-14: it switched browser tabs).
    PointerTo { x: i32, y: i32 },
    /// Press these keys in order, then release them in reverse (a user-bound chord).
    Chord(Vec<u16>),
    /// Something for the desktop session to do as the user: open a Facet window and/or run a command.
    /// facetd publishes it on the live feed; it never starts programs itself.
    Session { open: Option<String>, run: Option<String> },
    /// A scroll/zoom drag that produced wheel steps has ended (the contact lifted): release anything held for it.
    DragEnd,
    ModeChanged { from: String, to: String, label: String, reason: &'static str },
}

/// Stylus geometry from the device's ABS resolution (units per mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub x_units_per_mm: f64,
    pub y_units_per_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Pen,
    Rubber,
}

impl Tool {
    fn code(self) -> u16 {
        match self {
            Tool::Pen => BTN_TOOL_PEN,
            Tool::Rubber => BTN_TOOL_RUBBER,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Pen {
    x: i32,
    y: i32,
    side: bool,
    touch: bool,
    pressure: i32,
    raw_pen: bool,
    raw_rubber: bool,
}

/// Settled pen state for the live feed (device units).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PenView {
    pub x: i32,
    pub y: i32,
    pub pressure: i32,
    pub in_range: bool,
    pub touch: bool,
    pub side: bool,
    pub rubber: bool,
}

#[derive(Debug, Clone)]
struct Drag {
    /// Started by the eraser end: both axes count (up/right = in).
    eraser: bool,
    /// A contact that never moves is dropped, not replayed as a tap (eraser gestures, and full-switch modes).
    swallow_tap: bool,
    action: DragAction,
    start: (i32, i32),
    last: (i32, i32),
    active: bool,
    rem_v: f64,
    rem_h: f64,
}

/// Where the side button stands between the hardware and the cloned stylus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// Not pressed, or nothing owed to the desktop.
    Up,
    /// Pressed in hover and not yet delivered: it may become a drag, a tap, or half of a double-click.
    Withheld,
    /// Delivered to the clone as pressed.
    Forwarded,
    /// Used up by a scroll/zoom drag: its release must not reach the desktop as a click.
    Consumed,
}

pub struct Engine {
    cfg: Config,
    geom: Geometry,
    mode: String,
    last_activity_ms: u64,
    pen: Pen,
    frame: Vec<Raw>,
    drag: Option<Drag>,
    side: Side,
    side_press_ms: u64,
    /// A quick hover click waiting to see whether a second one follows: its release time.
    pending_click: Option<u64>,
    /// The tool the desktop currently sees.
    tool: Option<Tool>,
    /// A raw tool state that differs from `tool`, and since when.
    tool_pending: Option<(Option<Tool>, u64)>,
    pressure_max: i32,
}

fn click() -> Vec<Out> {
    vec![
        Out::Stylus(vec![Raw::new(EV_KEY, BTN_STYLUS, 1), Raw::syn()]),
        Out::Stylus(vec![Raw::new(EV_KEY, BTN_STYLUS, 0), Raw::syn()]),
    ]
}

impl Engine {
    pub fn new(cfg: Config, geom: Geometry, now_ms: u64) -> Engine {
        let mode = cfg.default_mode.clone();
        Engine {
            cfg,
            geom,
            mode,
            last_activity_ms: now_ms,
            pen: Pen::default(),
            frame: vec![],
            drag: None,
            side: Side::Up,
            side_press_ms: 0,
            pending_click: None,
            tool: None,
            tool_pending: None,
            pressure_max: 4096,
        }
    }

    /// The stylus's ABS_PRESSURE maximum, for the tip-feel curve.
    pub fn set_pressure_max(&mut self, max: i32) {
        if max > 0 {
            self.pressure_max = max;
        }
    }

    pub fn mode(&self) -> &str {
        &self.mode
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn pen(&self) -> PenView {
        let p = &self.pen;
        PenView {
            x: p.x,
            y: p.y,
            pressure: if p.touch { self.cfg.tuning.map_pressure(p.pressure, self.pressure_max) } else { 0 },
            in_range: self.tool.is_some(),
            touch: p.touch && self.tool.is_some(),
            side: p.side,
            rubber: self.tool == Some(Tool::Rubber),
        }
    }

    /// True while something is waiting on the clock (a pending click or tool change): call `tick` every ~15 ms.
    pub fn wants_fast_tick(&self) -> bool {
        self.pending_click.is_some() || self.tool_pending.is_some()
    }

    /// Swap in a new (already validated) config. The current mode survives if it still exists.
    pub fn set_config(&mut self, cfg: Config) -> Vec<Out> {
        self.cfg = cfg;
        if !self.cfg.modes.contains_key(&self.mode) {
            let to = self.cfg.default_mode.clone();
            return self.switch(to, "config-reload");
        }
        vec![]
    }

    /// Display name of the current mode (its `label`, or the mode name when it has none).
    pub fn mode_label(&self) -> String {
        self.label(&self.mode)
    }

    fn label(&self, mode: &str) -> String {
        self.cfg.mode(mode).label.clone().unwrap_or_else(|| mode.to_string())
    }

    fn switch(&mut self, to: String, reason: &'static str) -> Vec<Out> {
        if to == self.mode {
            return vec![];
        }
        let from = std::mem::replace(&mut self.mode, to.clone());
        vec![Out::ModeChanged { from, label: self.label(&to), to, reason }]
    }

    /// Everything a bound gesture does: chord, session request, then the mode switch.
    fn fire(&mut self, t: Option<Trigger>, reason: &'static str) -> Vec<Out> {
        let Some(t) = t else { return vec![] };
        let mut out = vec![];
        if let Some(Ok(codes)) = t.keys.as_deref().map(crate::keys::parse_chord) {
            out.push(Out::Chord(codes));
        }
        if t.open.is_some() || t.run.is_some() {
            out.push(Out::Session { open: t.open, run: t.run });
        }
        if let Some(to) = t.goto {
            out.extend(self.switch(to, reason));
        }
        out
    }

    /// A top-button gesture arrived.
    pub fn on_top(&mut self, g: Top, now_ms: u64) -> Vec<Out> {
        self.last_activity_ms = now_ms;
        let m = self.cfg.mode(&self.mode);
        let t = match g {
            Top::Single => &m.top_single,
            Top::Double => &m.top_double,
            Top::Hold => &m.top_hold,
        }
        .clone();
        // An unbound HOLD outside the default mode goes home, so there is always a way back.
        if t.is_none() && g == Top::Hold && self.mode != self.cfg.default_mode {
            let home = self.cfg.default_mode.clone();
            return self.switch(home, "top_hold-home");
        }
        self.fire(t, g.name())
    }

    /// Clock tick: settles a pending tool change, releases a lone hover click, applies a mode's idle timeout.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Out> {
        let mut out = vec![];
        // During a contact the tool is frozen, except that losing the pen altogether must still end the contact.
        if !self.pen.touch || self.raw_tool().is_none() {
            out.extend(self.settle_tool(now_ms, false));
        }
        if let Some(t1) = self.pending_click {
            // A second press that began inside the window and is still short enough to be a click is in
            // progress: its release decides, not the clock.
            let second_held = self.side == Side::Withheld
                && self.side_press_ms.saturating_sub(t1) <= SIDE_DOUBLE_GAP_MS
                && now_ms.saturating_sub(self.side_press_ms) <= SIDE_CLICK_MAX_MS;
            if !second_held && now_ms.saturating_sub(t1) > SIDE_DOUBLE_GAP_MS {
                self.pending_click = None;
                let full = self.cfg.mode(&self.mode).never_clicks();
                if self.tool.is_some() && !full {
                    out.extend(click());
                }
            }
        }
        if self.mode != self.cfg.default_mode {
            if let Some(t) = self.cfg.mode(&self.mode).timeout_s {
                if now_ms.saturating_sub(self.last_activity_ms) >= t * 1000 {
                    let to = self.cfg.default_mode.clone();
                    out.extend(self.switch(to, "timeout"));
                }
            }
        }
        out
    }

    /// One raw event from the hardware stylus. Output is produced at SYN_REPORT boundaries.
    pub fn on_stylus(&mut self, ev: Raw, now_ms: u64) -> Vec<Out> {
        if !(ev.kind == EV_SYN && ev.code == SYN_REPORT) {
            self.frame.push(ev);
            return vec![];
        }
        self.last_activity_ms = now_ms;
        let frame = std::mem::take(&mut self.frame);
        self.process_frame(frame, now_ms)
    }

    fn raw_tool(&self) -> Option<Tool> {
        if self.pen.raw_rubber {
            Some(Tool::Rubber)
        } else if self.pen.raw_pen {
            Some(Tool::Pen)
        } else {
            None
        }
    }

    fn set_tool(&mut self, new: Option<Tool>) -> Vec<Out> {
        let mut out = vec![];
        if let Some(old) = self.tool {
            if self.side == Side::Forwarded {
                out.push(Out::Stylus(vec![Raw::new(EV_KEY, BTN_STYLUS, 0), Raw::syn()]));
            }
            self.side = Side::Up;
            // A finished hover click whose double-click window is cut short by the pen leaving is still a click.
            if self.pending_click.take().is_some() && new.is_none() && !self.cfg.mode(&self.mode).never_clicks() {
                out.extend(click());
            }
            out.push(Out::Stylus(vec![Raw::new(EV_KEY, old.code(), 0), Raw::syn()]));
        }
        if let Some(n) = new {
            out.push(Out::Stylus(vec![
                Raw::new(EV_ABS, ABS_X, self.pen.x),
                Raw::new(EV_ABS, ABS_Y, self.pen.y),
                Raw::new(EV_KEY, n.code(), 1),
                Raw::syn(),
            ]));
        }
        self.tool = new;
        self.tool_pending = None;
        out
    }

    /// The pen vanished while touching: end whatever the contact was doing, as a tip-up would have.
    fn lose_contact(&mut self) -> Vec<Out> {
        self.pen.touch = false;
        self.pen.pressure = 0;
        match self.drag.take() {
            Some(d) if d.active => vec![Out::DragEnd],
            Some(_) => vec![], // a swallowed contact never reached the desktop
            None => vec![Out::Stylus(vec![Raw::new(EV_KEY, BTN_TOUCH, 0), Raw::new(EV_ABS, ABS_PRESSURE, 0), Raw::syn()])],
        }
    }

    fn settle_tool(&mut self, now: u64, touch_began: bool) -> Vec<Out> {
        let raw = self.raw_tool();
        if raw == self.tool {
            self.tool_pending = None;
            return vec![];
        }
        if self.tool.is_none() {
            return self.set_tool(raw); // proximity-in is never delayed
        }
        if self.pen.touch {
            if touch_began && raw.is_some() {
                return self.set_tool(raw); // the end that touched is the tool for this contact
            }
            let since = match self.tool_pending {
                Some((t, s)) if t == raw => s,
                _ => {
                    self.tool_pending = Some((raw, now)); // frozen during contact; settles after lift
                    now
                }
            };
            // ...unless the pen is simply gone (no tip-up arrived): then the contact is over.
            if raw.is_none() && now.saturating_sub(since) >= PROX_OUT_HOLD_MS {
                let mut out = self.lose_contact();
                out.extend(self.set_tool(None));
                return out;
            }
            return vec![];
        }
        let since = match self.tool_pending {
            Some((t, s)) if t == raw => s,
            _ => {
                self.tool_pending = Some((raw, now));
                now
            }
        };
        let hold = if raw.is_none() { PROX_OUT_HOLD_MS } else { TOOL_SWITCH_HOLD_MS };
        if now.saturating_sub(since) >= hold {
            return self.set_tool(raw);
        }
        vec![]
    }

    fn process_frame(&mut self, frame: Vec<Raw>, now: u64) -> Vec<Out> {
        let before_touch = self.pen.touch;
        let mut rest: Vec<Raw> = Vec::with_capacity(frame.len());
        for e in frame {
            match (e.kind, e.code) {
                (EV_ABS, ABS_X) => self.pen.x = e.value,
                (EV_ABS, ABS_Y) => self.pen.y = e.value,
                (EV_ABS, ABS_PRESSURE) => self.pen.pressure = e.value,
                (EV_KEY, BTN_STYLUS) => self.pen.side = e.value != 0,
                (EV_KEY, BTN_TOUCH) => self.pen.touch = e.value != 0,
                (EV_KEY, BTN_TOOL_PEN) => {
                    self.pen.raw_pen = e.value != 0;
                    continue; // tool events are re-issued by settle_tool
                }
                (EV_KEY, BTN_TOOL_RUBBER) => {
                    self.pen.raw_rubber = e.value != 0;
                    continue;
                }
                _ => {}
            }
            rest.push(e);
        }
        let touch_began = self.pen.touch && !before_touch;
        // On the frame the tip lifts, the lift belongs to the tool that made the contact: a tool change that
        // was waiting settles on the next tick, after the tip-up has gone out.
        let touch_ended = before_touch && !self.pen.touch;
        let mut out = if touch_ended && self.tool.is_some() { vec![] } else { self.settle_tool(now, touch_began) };
        if self.tool.is_none() {
            // The pen left range mid-drag (no tip-up seen): the drag is over, and Ctrl must not stay held.
            if self.drag.take().is_some_and(|d| d.active) {
                out.push(Out::DragEnd);
            }
            return out;
        }
        let rubber = self.tool == Some(Tool::Rubber);
        let mode = self.cfg.mode(&self.mode);
        let action = mode.side_drag;
        let full_switch = mode.never_clicks();
        let tip_action = mode.tip_drag;
        let hold_side = full_switch || ((action != DragAction::Passthrough || mode.side_double.is_some()) && !rubber);

        // 1. Ongoing drag: swallow everything until the tip lifts.
        if let Some(mut d) = self.drag.take() {
            if self.pen.touch {
                // Hand-tool mode: the side button is a live modifier. Press it mid-drag and the pan becomes a
                // zoom; release it and it is a pan again (Joe 2026-12-14).
                if full_switch && !d.eraser {
                    let want = if self.pen.side { action } else { tip_action };
                    if want != DragAction::Passthrough && want != d.action {
                        if d.active {
                            out.push(Out::DragEnd); // zoom -> pan: let go of Ctrl now, not at the next step
                        }
                        d.action = want;
                        d.last = (self.pen.x, self.pen.y);
                        d.rem_v = 0.0;
                        d.rem_h = 0.0;
                    }
                }
                out.extend(self.drag_motion(&mut d));
                if d.active {
                    self.side = Side::Consumed;
                }
                self.drag = Some(d);
                return out;
            }
            // Tip lifted. A drag that never passed the threshold was a side+tap: replay it as one.
            if d.active {
                out.push(Out::DragEnd);
            }
            if d.eraser {
                return out; // an eraser gesture never reaches the desktop, moved or not
            }
            if !d.active && d.swallow_tap {
                self.side = if self.pen.side { Side::Consumed } else { Side::Up };
                return out;
            }
            if !d.active {
                out.extend(self.replay_side_tap(&rest));
                self.side = if self.pen.side { Side::Forwarded } else { Side::Up };
            } else if !self.pen.side {
                self.side = Side::Up;
            }
            return out;
        }

        // 2. Contact begins.
        if touch_began {
            if self.pending_click.take().is_some() && !full_switch {
                out.extend(click()); // an earlier lone click is owed before this contact
            }
            let eraser_action = mode.eraser_drag;
            if rubber && eraser_action != DragAction::Passthrough {
                self.drag = Some(Drag {
                    eraser: true,
                    swallow_tap: true,
                    action: eraser_action,
                    start: (self.pen.x, self.pen.y),
                    last: (self.pen.x, self.pen.y),
                    active: false,
                    rem_v: 0.0,
                    rem_h: 0.0,
                });
                return out;
            }
            let side_pressed_now = rest.iter().any(|e| e.kind == EV_KEY && e.code == BTN_STYLUS && e.value != 0);
            let side_held = self.side == Side::Withheld || side_pressed_now;
            if action != DragAction::Passthrough && !rubber && self.pen.side && side_held {
                self.side = Side::Withheld;
                self.drag = Some(Drag {
                    eraser: false,
                    swallow_tap: full_switch,
                    action,
                    start: (self.pen.x, self.pen.y),
                    last: (self.pen.x, self.pen.y),
                    active: false,
                    rem_v: 0.0,
                    rem_h: 0.0,
                });
                return out; // hold the frame back until we know click vs drag
            }
            if full_switch && !rubber {
                // Hand-tool mode: the bare tip pans. Nothing of this contact reaches the desktop.
                self.drag = Some(Drag {
                    eraser: false,
                    swallow_tap: true,
                    action: mode.tip_drag,
                    start: (self.pen.x, self.pen.y),
                    last: (self.pen.x, self.pen.y),
                    active: false,
                    rem_v: 0.0,
                    rem_h: 0.0,
                });
                return out;
            }
            if self.side == Side::Withheld {
                // Side was held back in hover and this is a plain side+contact: deliver the press first.
                out.push(Out::Stylus(vec![Raw::new(EV_KEY, BTN_STYLUS, 1), Raw::syn()]));
                self.side = Side::Forwarded;
            }
        }

        // 3. Passthrough, with BTN_STYLUS routed through the side state.
        let mut pass: Vec<Raw> = vec![];
        for e in rest {
            if e.kind == EV_KEY && e.code == BTN_STYLUS {
                if e.value != 0 {
                    if hold_side && !self.pen.touch {
                        self.side = Side::Withheld;
                        self.side_press_ms = now;
                        continue;
                    }
                    self.side = Side::Forwarded;
                } else {
                    match std::mem::replace(&mut self.side, Side::Up) {
                        Side::Withheld => {
                            out.extend(self.hover_release(now));
                            continue;
                        }
                        Side::Consumed => continue,
                        Side::Forwarded | Side::Up => {}
                    }
                }
            }
            if e.kind == EV_ABS && e.code == ABS_PRESSURE {
                pass.push(Raw::new(EV_ABS, ABS_PRESSURE, self.cfg.tuning.map_pressure(e.value, self.pressure_max)));
                continue;
            }
            pass.push(e);
        }
        if !pass.is_empty() {
            pass.push(Raw::syn());
            out.push(Out::Stylus(pass));
        }
        out
    }

    /// The side button was released in hover without ever touching: a click, or half of a double-click.
    fn hover_release(&mut self, now: u64) -> Vec<Out> {
        let bound = self.cfg.mode(&self.mode).side_double.clone();
        // Full-switch mode: the pen never clicks. Its side clicks only count toward a double-click.
        let full = self.cfg.mode(&self.mode).never_clicks();
        let one = |on: bool| if on { click() } else { vec![] };
        let quick = now.saturating_sub(self.side_press_ms) <= SIDE_CLICK_MAX_MS;
        if !quick || bound.is_none() {
            let mut out = one(self.pending_click.take().is_some() && !full);
            out.extend(one(!full));
            return out;
        }
        if let Some(t1) = self.pending_click.take() {
            if self.side_press_ms.saturating_sub(t1) <= SIDE_DOUBLE_GAP_MS {
                return self.fire(bound, "side_double");
            }
            self.pending_click = Some(now);
            return one(!full); // the earlier click stood alone
        }
        self.pending_click = Some(now);
        vec![]
    }

    fn mm(&self, dx: i32, dy: i32) -> (f64, f64) {
        (dx as f64 / self.geom.x_units_per_mm, dy as f64 / self.geom.y_units_per_mm)
    }

    fn drag_motion(&self, d: &mut Drag) -> Vec<Out> {
        let (x, y) = (self.pen.x, self.pen.y);
        let mut out = vec![];
        if !d.active {
            let (tx, ty) = self.mm(x - d.start.0, y - d.start.1);
            if (tx * tx + ty * ty).sqrt() < self.cfg.tuning.drag_threshold_mm {
                return out;
            }
            d.active = true;
            // Aim the wheel at where the pen first touched, and keep it there for the whole drag.
            out.push(Out::PointerTo { x: d.start.0, y: d.start.1 });
        }
        let (dx, dy) = self.mm(x - d.last.0, y - d.last.1);
        d.last = (x, y);
        let t = &self.cfg.tuning;
        let sign = if t.natural_scroll { 1.0 } else { -1.0 };
        let (v, h, ctrl) = match d.action {
            // Natural: pen moves down -> content moves down -> scroll up (positive REL_WHEEL).
            // Pen moves right -> content moves right -> scroll left (negative REL_HWHEEL).
            DragAction::Scroll => (sign * dy / t.scroll_mm_per_detent, -sign * dx / t.scroll_mm_per_detent, false),
            // Pen up = zoom in = Ctrl + wheel up.
            // The eraser end has no "held" button, so both axes count: up or right = in, down or left = out.
            DragAction::Zoom if d.eraser => ((dx - dy) / t.zoom_mm_per_detent, 0.0, true),
            DragAction::Zoom => (-dy / t.zoom_mm_per_detent, 0.0, true),
            DragAction::Passthrough => (0.0, 0.0, false),
        };
        d.rem_v += v * HI_RES_PER_DETENT;
        d.rem_h += h * HI_RES_PER_DETENT;
        let (iv, ih) = (d.rem_v.trunc() as i32, d.rem_h.trunc() as i32);
        d.rem_v -= iv as f64;
        d.rem_h -= ih as f64;
        if iv != 0 || ih != 0 {
            out.push(Out::Wheel { v: iv, h: ih, ctrl });
        }
        out
    }

    /// The user held side and tapped without moving: give the desktop exactly that.
    fn replay_side_tap(&self, release_frame: &[Raw]) -> Vec<Out> {
        let (x, y) = (self.pen.x, self.pen.y);
        let pressure = release_frame.iter().find(|e| e.kind == EV_ABS && e.code == ABS_PRESSURE).map(|e| e.value);
        let mut down = vec![Raw::new(EV_ABS, ABS_X, x), Raw::new(EV_ABS, ABS_Y, y), Raw::new(EV_KEY, BTN_STYLUS, 1)];
        down.push(Raw::new(EV_KEY, BTN_TOUCH, 1));
        if let Some(p) = pressure {
            down.push(Raw::new(EV_ABS, ABS_PRESSURE, self.cfg.tuning.map_pressure(p.max(1), self.pressure_max)));
        }
        down.push(Raw::syn());
        let mut up = vec![Raw::new(EV_KEY, BTN_TOUCH, 0)];
        if !self.pen.side {
            up.push(Raw::new(EV_KEY, BTN_STYLUS, 0));
        }
        up.push(Raw::syn());
        vec![Out::Stylus(down), Out::Stylus(up)]
    }
}
