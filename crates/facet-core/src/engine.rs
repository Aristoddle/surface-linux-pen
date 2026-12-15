//! The pen pipeline as a pure function: raw stylus frames and top-button gestures in, output actions out.
//! `facetd` does only I/O around it (read evdev, write uinput), so every behaviour here is unit-testable.

use crate::config::{Config, DragAction, Trigger};

// Linux input codes (linux/input-event-codes.h). Kept here so the core has no evdev dependency.
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;
pub const SYN_REPORT: u16 = 0;
pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const BTN_TOOL_PEN: u16 = 0x140;
pub const BTN_TOOL_RUBBER: u16 = 0x141;
pub const BTN_TOUCH: u16 = 0x14a;
pub const BTN_STYLUS: u16 = 0x14b;

/// Hi-res wheel units per detent (REL_WHEEL_HI_RES convention).
pub const HI_RES_PER_DETENT: f64 = 120.0;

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
    ModeChanged { from: String, to: String, label: String, reason: &'static str },
}

/// Stylus geometry from the device's ABS resolution (units per mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub x_units_per_mm: f64,
    pub y_units_per_mm: f64,
}

#[derive(Debug, Clone, Default)]
struct Pen {
    x: i32,
    y: i32,
    side: bool,
    touch: bool,
    rubber: bool,
    pen_tool: bool,
    pressure: i32,
}

/// Raw pen state for the live feed (device units).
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
    action: DragAction,
    start: (i32, i32),
    last: (i32, i32),
    active: bool,
    rem_v: f64,
    rem_h: f64,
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
}

/// Where the side button stands between the hardware and the cloned stylus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// Not pressed (or pressed and fully delivered in passthrough).
    Up,
    /// Pressed in a drag mode; not yet delivered, because it may become a drag.
    Withheld,
    /// Delivered to the clone as pressed (after a side+tap replay while still held).
    Forwarded,
    /// Used up by a scroll/zoom drag: its release must not reach the desktop as a click.
    Consumed,
}

impl Engine {
    pub fn new(cfg: Config, geom: Geometry, now_ms: u64) -> Engine {
        let mode = cfg.default_mode.clone();
        Engine { cfg, geom, mode, last_activity_ms: now_ms, pen: Pen::default(), frame: vec![], drag: None, side: Side::Up }
    }

    pub fn mode(&self) -> &str {
        &self.mode
    }

    pub fn pen(&self) -> PenView {
        let p = &self.pen;
        PenView {
            x: p.x,
            y: p.y,
            pressure: if p.touch { p.pressure } else { 0 },
            in_range: p.pen_tool || p.rubber,
            touch: p.touch,
            side: p.side,
            rubber: p.rubber,
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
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

    /// A top-button gesture arrived.
    pub fn on_top(&mut self, g: Top, now_ms: u64) -> Vec<Out> {
        self.last_activity_ms = now_ms;
        let default = self.cfg.default_mode.clone();
        // Safety rule: outside the default mode, HOLD always goes home.
        if g == Top::Hold && self.mode != default {
            return self.switch(default, "top_hold-home");
        }
        let m = self.cfg.mode(&self.mode);
        let t = match g {
            Top::Single => &m.top_single,
            Top::Double => &m.top_double,
            Top::Hold => &m.top_hold,
        };
        match t.clone() {
            Some(Trigger { goto: Some(to) }) => self.switch(to, g.name()),
            _ => vec![],
        }
    }

    /// Clock tick: applies the idle timeout of a non-default mode.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Out> {
        if self.mode == self.cfg.default_mode {
            return vec![];
        }
        if let Some(t) = self.cfg.mode(&self.mode).timeout_s {
            if now_ms.saturating_sub(self.last_activity_ms) >= t * 1000 {
                let to = self.cfg.default_mode.clone();
                return self.switch(to, "timeout");
            }
        }
        vec![]
    }

    /// One raw event from the hardware stylus. Output is produced at SYN_REPORT boundaries.
    pub fn on_stylus(&mut self, ev: Raw, now_ms: u64) -> Vec<Out> {
        if !(ev.kind == EV_SYN && ev.code == SYN_REPORT) {
            self.frame.push(ev);
            return vec![];
        }
        self.last_activity_ms = now_ms;
        let frame = std::mem::take(&mut self.frame);
        self.process_frame(frame)
    }

    fn process_frame(&mut self, frame: Vec<Raw>) -> Vec<Out> {
        let before = self.pen.clone();
        for e in &frame {
            match (e.kind, e.code) {
                (EV_ABS, ABS_X) => self.pen.x = e.value,
                (EV_ABS, ABS_Y) => self.pen.y = e.value,
                (EV_KEY, BTN_STYLUS) => self.pen.side = e.value != 0,
                (EV_KEY, BTN_TOUCH) => self.pen.touch = e.value != 0,
                (EV_KEY, BTN_TOOL_RUBBER) => self.pen.rubber = e.value != 0,
                (EV_KEY, BTN_TOOL_PEN) => self.pen.pen_tool = e.value != 0,
                (EV_ABS, 24) => self.pen.pressure = e.value,
                _ => {}
            }
        }
        let action = self.cfg.mode(&self.mode).side_drag;
        let mut out = vec![];

        // 1. Ongoing drag: swallow everything until the tip lifts.
        if let Some(mut d) = self.drag.take() {
            if self.pen.touch {
                out.extend(self.drag_motion(&mut d));
                if d.active {
                    self.side = Side::Consumed;
                }
                self.drag = Some(d);
                return out;
            }
            // Tip lifted. A drag that never passed the threshold was a side+tap: replay it as one.
            if !d.active {
                out.extend(self.replay_side_tap(&frame));
                self.side = if self.pen.side { Side::Forwarded } else { Side::Up };
            } else if !self.pen.side {
                self.side = Side::Up;
            }
            return out;
        }

        // 2. Start of a drag: side held back, the tip just touched, in a drag mode, not the eraser.
        let side_pressed_now = frame.iter().any(|e| e.kind == EV_KEY && e.code == BTN_STYLUS && e.value != 0);
        let withheld = self.side == Side::Withheld || (side_pressed_now && action != DragAction::Passthrough);
        if action != DragAction::Passthrough && !self.pen.rubber && self.pen.side && withheld && self.pen.touch && !before.touch {
            self.side = Side::Withheld;
            self.drag = Some(Drag {
                action,
                start: (self.pen.x, self.pen.y),
                last: (self.pen.x, self.pen.y),
                active: false,
                rem_v: 0.0,
                rem_h: 0.0,
            });
            return out; // hold the frame back until we know click vs drag
        }

        // 3. Passthrough, with BTN_STYLUS routed through the side state.
        let mut pass: Vec<Raw> = vec![];
        for e in frame {
            if e.kind == EV_KEY && e.code == BTN_STYLUS {
                if e.value != 0 {
                    if action != DragAction::Passthrough && !self.pen.rubber {
                        self.side = Side::Withheld;
                        continue;
                    }
                    self.side = Side::Up;
                } else {
                    match std::mem::replace(&mut self.side, Side::Up) {
                        Side::Withheld => {
                            // Released in hover without a drag: deliver the click the user made.
                            out.push(Out::Stylus(vec![Raw::new(EV_KEY, BTN_STYLUS, 1), Raw::syn()]));
                        }
                        Side::Consumed => continue,
                        Side::Forwarded | Side::Up => {}
                    }
                }
            }
            pass.push(e);
        }
        if !pass.is_empty() {
            pass.push(Raw::syn());
            out.push(Out::Stylus(pass));
        }
        out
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
        let pressure = release_frame.iter().find(|e| e.kind == EV_ABS && e.code == 24).map(|e| e.value);
        let mut down = vec![Raw::new(EV_ABS, ABS_X, x), Raw::new(EV_ABS, ABS_Y, y), Raw::new(EV_KEY, BTN_STYLUS, 1)];
        down.push(Raw::new(EV_KEY, BTN_TOUCH, 1));
        if let Some(p) = pressure {
            down.push(Raw::new(EV_ABS, 24, p.max(1)));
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
