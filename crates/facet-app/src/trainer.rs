//! The Trainer: a fixed list of pen gestures and, for each, a detector over the live pen feed.
//! Pure: detectors read a time-ordered slice of `PenLive` and a clock value; `Session` is a state machine
//! driven by `observe` and `tick` with the time passed in. Nothing here reads a socket or draws.

use facet_core::{PenLive, Top};

/// Every number a detector compares against. Distances are fractions of the screen (`PenLive::x`/`y`),
/// pressure is a fraction of the pen's range, times are milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Hover: in range and not touching for at least this long.
    pub hover_hold_ms: u64,
    /// Tap: the touch lasts at most this long...
    pub tap_max_ms: u64,
    /// ...and the tip moves less than this from where it landed.
    pub tap_max_travel: f32,
    /// Pressure: the stroke has a sample below this...
    pub light_pressure: f32,
    /// ...and a later sample above this.
    pub hard_pressure: f32,
    /// Side + tap: the touch is shorter than this.
    pub side_tap_max_ms: u64,
    /// Side + drag (scroll, zoom): the tip moves up or down more than this.
    pub drag_min_dy: f32,
    /// Eraser: the eraser end moves more than this while touching.
    pub eraser_min_travel: f32,
    /// How long the tick stays up before the next step starts.
    pub tick_ms: u64,
}

pub const LIMITS: Limits = Limits {
    hover_hold_ms: 300,
    tap_max_ms: 400,
    tap_max_travel: 0.02,
    light_pressure: 0.3,
    hard_pressure: 0.7,
    side_tap_max_ms: 400,
    drag_min_dy: 0.05,
    eraser_min_travel: 0.03,
    tick_ms: 900,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Hover,
    Tap,
    Pressure,
    SideHover,
    SideTap,
    SideDrag,
    Eraser,
    TopSingle,
    TopDouble,
    TopHold,
    Zoom,
}

impl Step {
    pub const ALL: [Step; 11] = [
        Step::Hover,
        Step::Tap,
        Step::Pressure,
        Step::SideHover,
        Step::SideTap,
        Step::SideDrag,
        Step::Eraser,
        Step::TopSingle,
        Step::TopDouble,
        Step::TopHold,
        Step::Zoom,
    ];

    /// Also the clip's directory under `assets/trainer/` and the fixture's name under `fixtures/live/`.
    pub fn key(self) -> &'static str {
        match self {
            Step::Hover => "hover",
            Step::Tap => "tap",
            Step::Pressure => "pressure",
            Step::SideHover => "side-hover",
            Step::SideTap => "side-tap",
            Step::SideDrag => "side-drag",
            Step::Eraser => "eraser",
            Step::TopSingle => "top-single",
            Step::TopDouble => "top-double",
            Step::TopHold => "top-hold",
            Step::Zoom => "zoom",
        }
    }

    pub fn from_key(key: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|s| s.key() == key.trim())
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::Hover => "Hover",
            Step::Tap => "Tap",
            Step::Pressure => "Press harder",
            Step::SideHover => "Side button",
            Step::SideTap => "Side button + tap",
            Step::SideDrag => "Side button + drag",
            Step::Eraser => "Eraser",
            Step::TopSingle => "Top button: click",
            Step::TopDouble => "Top button: double click",
            Step::TopHold => "Top button: hold",
            Step::Zoom => "Zoom",
        }
    }

    /// One line, plain words: what to do with the pen.
    pub fn instruction(self) -> &'static str {
        match self {
            Step::Hover => "Hold the tip just above the screen without touching it.",
            Step::Tap => "Tap the screen once with the tip.",
            Step::Pressure => "Draw a line: start lightly, then press hard.",
            Step::SideHover => "Hold the tip above the screen and press the side button.",
            Step::SideTap => "Hold the side button and tap the screen.",
            Step::SideDrag => "Hold the side button and drag the tip up or down.",
            Step::Eraser => "Turn the pen over and rub the screen with the eraser end.",
            Step::TopSingle => "Click the top button once.",
            Step::TopDouble => "Click the top button twice, quickly.",
            Step::TopHold => "Press the top button and hold it for a second.",
            Step::Zoom => "Double click the top button, then hold the side button and drag up or down.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Done,
    NotYet,
}

/// What was known when a step began. `state` is the last line received before it (None: nothing yet);
/// `t_ms` is that moment on the feed's clock.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Start {
    pub t_ms: u64,
    pub state: Option<PenLive>,
}

fn dist(a: &PenLive, b: &PenLive) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// One touch that began after the step started: its touching samples, and the sample that lifted it.
struct Stroke<'a> {
    samples: &'a [PenLive],
    lifted: Option<&'a PenLive>,
}

impl Stroke<'_> {
    fn first(&self) -> &PenLive {
        &self.samples[0]
    }
    fn travel(&self) -> f32 {
        self.samples.iter().map(|s| dist(s, self.first())).fold(0.0, f32::max)
    }
    /// Milliseconds from landing to lifting; None while still down.
    fn length_ms(&self) -> Option<u64> {
        self.lifted.map(|l| l.t_ms.saturating_sub(self.first().t_ms))
    }
}

/// Touches that land after the step started. A touch already down at the start is not one of them, and
/// with nothing known about the start a touch that is down in the first line is taken to be older.
fn strokes<'a>(start: &Start, events: &'a [PenLive]) -> Vec<Stroke<'a>> {
    let mut out = Vec::new();
    let mut prev_touching = start.state.as_ref().map_or(true, |s| s.touching);
    let mut i = 0;
    while i < events.len() {
        if events[i].touching && !prev_touching {
            let end = events[i..].iter().position(|e| !e.touching).map_or(events.len(), |n| i + n);
            out.push(Stroke { samples: &events[i..end], lifted: events.get(end) });
            prev_touching = false;
            i = end;
        } else {
            prev_touching = events[i].touching;
            i += 1;
        }
    }
    out
}

/// The largest up/down distance covered inside one stretch of side button + touching that `counts`.
fn side_drag(events: &[PenLive], counts: impl Fn(&PenLive) -> bool) -> f32 {
    let mut best = 0.0f32;
    let mut origin: Option<f32> = None;
    for e in events {
        if e.side && e.touching {
            let y0 = *origin.get_or_insert(e.y);
            if counts(e) {
                best = best.max((e.y - y0).abs());
            }
        } else {
            origin = None;
        }
    }
    best
}

/// The first line after the start whose top-button gesture is new and is `gesture`.
fn top_gesture(start: &Start, events: &[PenLive], gesture: Top) -> Option<usize> {
    // With nothing known about the start, the first line is the baseline and cannot itself count.
    let (base, from) = match &start.state {
        Some(s) => (s.top_seq, 0),
        None => (events.first()?.top_seq, 1),
    };
    events.iter().enumerate().skip(from).find(|(_, e)| e.top_seq > base && e.last_top.as_deref() == Some(gesture.name())).map(|(i, _)| i)
}

/// Has `step` been done? `events` are the lines received since the step began, oldest first; `now_ms` is
/// the present on the feed's clock (a pen held still sends no lines, so time has to come from outside).
pub fn detect(step: Step, start: &Start, events: &[PenLive], now_ms: u64) -> Verdict {
    let l = LIMITS;
    let done = match step {
        Step::Hover => {
            // The state at the start still holds until the first line, so it opens the timeline.
            let opening = start.state.as_ref().map(|s| (start.t_ms, s));
            let timeline: Vec<(u64, &PenLive)> = opening.into_iter().chain(events.iter().map(|e| (e.t_ms.max(start.t_ms), e))).collect();
            let mut since: Option<u64> = None;
            let mut held = false;
            for (i, (t, e)) in timeline.iter().enumerate() {
                if e.in_range && !e.touching {
                    let from = *since.get_or_insert(*t);
                    let until = timeline.get(i + 1).map_or(now_ms, |n| n.0);
                    held |= until.saturating_sub(from) >= l.hover_hold_ms;
                } else {
                    since = None;
                }
            }
            held
        }
        Step::Tap => strokes(start, events).iter().any(|s| {
            s.length_ms().is_some_and(|ms| ms <= l.tap_max_ms) && s.travel() < l.tap_max_travel && s.samples.iter().all(|e| !e.side && !e.eraser)
        }),
        Step::Pressure => strokes(start, events).iter().any(|s| {
            let light = s.samples.iter().position(|e| e.pressure < l.light_pressure);
            light.is_some_and(|i| s.samples[i..].iter().any(|e| e.pressure > l.hard_pressure))
        }),
        Step::SideHover => start.state.iter().chain(events).any(|e| e.side && e.in_range && !e.touching),
        Step::SideTap => strokes(start, events).iter().any(|s| s.length_ms().is_some_and(|ms| ms < l.side_tap_max_ms) && s.samples.iter().all(|e| e.side)),
        Step::SideDrag => side_drag(events, |_| true) > l.drag_min_dy,
        Step::Eraser => strokes(start, events).iter().any(|s| s.samples.iter().all(|e| e.eraser) && s.travel() > l.eraser_min_travel),
        Step::TopSingle => top_gesture(start, events, Top::Single).is_some(),
        Step::TopDouble => top_gesture(start, events, Top::Double).is_some(),
        Step::TopHold => top_gesture(start, events, Top::Hold).is_some(),
        Step::Zoom => {
            let start_mode = start.state.as_ref().or(events.first()).map(|s| s.mode.clone()).unwrap_or_default();
            top_gesture(start, events, Top::Double).is_some_and(|i| side_drag(&events[i..], |e| e.mode != start_mode) > l.drag_min_dy)
        }
    };
    if done {
        Verdict::Done
    } else {
        Verdict::NotYet
    }
}

// ---------- the session: which step is showing, what happened to each ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for the gesture of step `i`.
    Waiting(usize),
    /// Step `i` was just detected at `at_ms`; the tick is showing.
    Ticked { step: usize, at_ms: u64 },
    Summary,
}

/// Lines kept for the step in progress. At one line per 16 ms this is about a minute of pen movement.
pub const STEP_EVENTS_CAP: usize = 4096;

/// All times given to a `Session` are milliseconds on one local, monotonic clock.
#[derive(Debug, Clone)]
pub struct Session {
    phase: Phase,
    results: Vec<Option<Outcome>>,
    start: Start,
    events: Vec<PenLive>,
    /// The newest line and the local time it arrived: together they give the feed's clock.
    last: Option<(PenLive, u64)>,
}

impl Session {
    pub fn new() -> Session {
        Session { phase: Phase::Waiting(0), results: vec![None; Step::ALL.len()], start: Start::default(), events: Vec::new(), last: None }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn results(&self) -> &[Option<Outcome>] {
        &self.results
    }
    /// The step whose clip and instruction are showing (also while its tick is up).
    pub fn current(&self) -> Option<Step> {
        match self.phase {
            Phase::Waiting(i) | Phase::Ticked { step: i, .. } => Step::ALL.get(i).copied(),
            Phase::Summary => None,
        }
    }
    pub fn count(&self, outcome: Outcome) -> usize {
        self.results.iter().filter(|r| **r == Some(outcome)).count()
    }

    /// The present on the feed's clock: the newest line's time plus how long ago it arrived.
    fn feed_now(&self, now_ms: u64) -> u64 {
        self.last.as_ref().map_or(0, |(l, at)| l.t_ms + now_ms.saturating_sub(*at))
    }

    fn begin(&mut self, i: usize, now_ms: u64) {
        self.phase = if i < Step::ALL.len() { Phase::Waiting(i) } else { Phase::Summary };
        self.start = Start { t_ms: self.feed_now(now_ms), state: self.last.as_ref().map(|(l, _)| l.clone()) };
        self.events.clear();
    }

    /// Take the lines that arrived since the last call (oldest first), then judge the step in progress.
    pub fn observe(&mut self, new: &[PenLive], now_ms: u64) {
        if let Some(l) = new.last() {
            self.last = Some((l.clone(), now_ms));
        }
        if let Phase::Ticked { step, at_ms } = self.phase {
            // Whatever the pen did while the tick was up belongs to no step.
            if now_ms.saturating_sub(at_ms) >= LIMITS.tick_ms {
                self.begin(step + 1, now_ms);
            }
            return;
        }
        let Phase::Waiting(i) = self.phase else { return };
        self.events.extend_from_slice(new);
        if self.events.len() > STEP_EVENTS_CAP {
            // Keep the newer half; the last dropped line becomes the state the step "started" from.
            let cut = self.events.len() - STEP_EVENTS_CAP / 2;
            let dropped = self.events[cut - 1].clone();
            self.events.drain(..cut);
            self.start = Start { t_ms: dropped.t_ms, state: Some(dropped) };
        }
        if detect(Step::ALL[i], &self.start, &self.events, self.feed_now(now_ms)) == Verdict::Done {
            self.results[i] = Some(Outcome::Passed);
            self.phase = Phase::Ticked { step: i, at_ms: now_ms };
        }
    }

    /// Leave the step in progress as skipped and show the next one. A step whose tick is up stays passed.
    pub fn skip(&mut self, now_ms: u64) {
        match self.phase {
            Phase::Waiting(i) => {
                self.results[i] = Some(Outcome::Skipped);
                self.begin(i + 1, now_ms);
            }
            Phase::Ticked { step, .. } => self.begin(step + 1, now_ms),
            Phase::Summary => {}
        }
    }

    pub fn can_go_back(&self) -> bool {
        !matches!(self.phase, Phase::Waiting(0))
    }

    /// Show the previous step again, to be done again: its result is cleared.
    pub fn back(&mut self, now_ms: u64) {
        let to = match self.phase {
            Phase::Waiting(0) => return,
            Phase::Waiting(i) => i - 1,
            Phase::Ticked { step, .. } => step,
            Phase::Summary => Step::ALL.len() - 1,
        };
        self.results[to] = None;
        self.begin(to, now_ms);
    }

    /// The feed broke off or a new connection began: nothing known before this moment can be trusted (the
    /// pen service may have restarted and be counting top-button gestures from zero again). The step in
    /// progress begins again knowing nothing, so the next line received is its baseline. Results are kept.
    pub fn interrupt(&mut self, now_ms: u64) {
        self.last = None;
        if let Phase::Waiting(i) = self.phase {
            self.begin(i, now_ms);
        }
    }

    /// The page was hidden for a while: what the pen did meanwhile counts for nothing. `latest` is the
    /// newest line that arrived while away (None: nothing did). The step in progress begins again.
    pub fn resume(&mut self, latest: Option<PenLive>, now_ms: u64) {
        if let Some(l) = latest {
            self.last = Some((l, now_ms));
        }
        match self.phase {
            Phase::Waiting(i) => self.begin(i, now_ms),
            Phase::Ticked { step, .. } => self.begin(step + 1, now_ms),
            Phase::Summary => {}
        }
    }

    pub fn restart(&mut self, now_ms: u64) {
        self.results = vec![None; Step::ALL.len()];
        self.begin(0, now_ms);
    }

    /// Development and screenshots: open at step `i` (`Step::ALL.len()` = the summary).
    pub fn jump(&mut self, i: usize, now_ms: u64) {
        self.begin(i.min(Step::ALL.len()), now_ms);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A line at `t_ms`, hovering at the middle of the screen in "ink" mode, changed by `f`.
    pub fn at(t_ms: u64, f: impl FnOnce(&mut PenLive)) -> PenLive {
        let mut p = PenLive { t_ms, in_range: true, x: 0.5, y: 0.5, mode: "ink".into(), ..Default::default() };
        f(&mut p);
        p
    }
    fn hover(t: u64) -> PenLive {
        at(t, |_| {})
    }
    fn away(t: u64) -> PenLive {
        at(t, |p| p.in_range = false)
    }
    fn touch(t: u64, x: f32, y: f32, pressure: f32) -> PenLive {
        at(t, |p| {
            p.touching = true;
            p.x = x;
            p.y = y;
            p.pressure = pressure;
        })
    }
    fn side(mut p: PenLive) -> PenLive {
        p.side = true;
        p
    }
    fn eraser(mut p: PenLive) -> PenLive {
        p.eraser = true;
        p
    }
    fn top(t: u64, seq: u64, gesture: Top) -> PenLive {
        at(t, |p| {
            p.top_seq = seq;
            p.last_top = Some(gesture.name().into());
        })
    }
    fn mode(mut p: PenLive, m: &str) -> PenLive {
        p.mode = m.into();
        p
    }
    /// The step began at t = 1000 with the pen out of range.
    fn began() -> Start {
        Start { t_ms: 1000, state: Some(away(900)) }
    }
    fn done(step: Step, start: &Start, events: &[PenLive], now: u64) -> bool {
        detect(step, start, events, now) == Verdict::Done
    }

    #[test]
    fn the_steps_and_their_keys() {
        assert_eq!(Step::ALL.len(), 11);
        let keys: Vec<_> = Step::ALL.iter().map(|s| s.key()).collect();
        assert_eq!(keys, ["hover", "tap", "pressure", "side-hover", "side-tap", "side-drag", "eraser", "top-single", "top-double", "top-hold", "zoom"]);
        for s in Step::ALL {
            assert_eq!(Step::from_key(s.key()), Some(s));
            assert!(!s.title().is_empty() && s.instruction().ends_with('.'));
        }
        assert_eq!(Step::from_key("nope"), None);
    }

    #[test]
    fn hover_needs_300_ms_in_range_without_touching() {
        let ev = [hover(1100)];
        assert!(!done(Step::Hover, &began(), &ev, 1399));
        assert!(done(Step::Hover, &began(), &ev, 1400), "a still pen sends no lines: the clock finishes the hold");
        assert!(done(Step::Hover, &began(), &[hover(1100), hover(1250), hover(1420)], 1420));
        // nearest wrong gesture: the pen comes down and touches before the 300 ms are up, twice
        let dip = [hover(1100), touch(1300, 0.5, 0.5, 0.4), hover(1500), touch(1700, 0.5, 0.5, 0.4)];
        assert!(!done(Step::Hover, &began(), &dip, 5000));
        // out of range is not hovering
        assert!(!done(Step::Hover, &began(), &[away(1100)], 9000));
    }

    #[test]
    fn hover_from_before_the_step_does_not_count_but_a_hover_that_continues_does() {
        // hovered for a second and left, all before the step began
        let start = Start { t_ms: 3000, state: Some(away(2500)) };
        assert!(!done(Step::Hover, &start, &[], 9000));
        // already hovering when the step begins: the 300 ms run from the start, not from the older line
        let start = Start { t_ms: 3000, state: Some(hover(1000)) };
        assert!(!done(Step::Hover, &start, &[], 3299));
        assert!(done(Step::Hover, &start, &[], 3300));
    }

    #[test]
    fn tap_is_a_short_touch_that_stays_put() {
        let tap = [hover(1100), touch(1200, 0.5, 0.5, 0.4), touch(1260, 0.505, 0.5, 0.5), hover(1350)];
        assert!(done(Step::Tap, &began(), &tap, 1400));
        assert!(!done(Step::Tap, &began(), &tap[..3], 1400), "not a tap until the tip lifts");
        // nearest wrong gestures: held too long, moved too far, side button held, eraser end
        let long = [hover(1100), touch(1200, 0.5, 0.5, 0.4), hover(1601)];
        assert!(!done(Step::Tap, &began(), &long, 2000));
        let moved = [hover(1100), touch(1200, 0.5, 0.5, 0.4), touch(1250, 0.53, 0.5, 0.4), hover(1300)];
        assert!(!done(Step::Tap, &began(), &moved, 2000));
        let with_side = [hover(1100), side(touch(1200, 0.5, 0.5, 0.4)), hover(1300)];
        assert!(!done(Step::Tap, &began(), &with_side, 2000));
        let flipped = [hover(1100), eraser(touch(1200, 0.5, 0.5, 0.4)), hover(1300)];
        assert!(!done(Step::Tap, &began(), &flipped, 2000));
    }

    #[test]
    fn a_touch_that_was_already_down_when_the_step_began_is_not_a_tap() {
        let start = Start { t_ms: 1000, state: Some(touch(950, 0.5, 0.5, 0.4)) };
        assert!(!done(Step::Tap, &start, &[hover(1050)], 2000));
        // and with nothing known about the start, a first line that is already touching is taken to be older
        let unknown = Start::default();
        assert!(!done(Step::Tap, &unknown, &[touch(1010, 0.5, 0.5, 0.4), hover(1050)], 2000));
        // the next tap counts
        assert!(done(Step::Tap, &unknown, &[touch(1010, 0.5, 0.5, 0.4), hover(1050), touch(1500, 0.5, 0.5, 0.4), hover(1600)], 2000));
    }

    #[test]
    fn pressure_is_light_then_hard_in_one_stroke() {
        let stroke = [hover(1100), touch(1200, 0.3, 0.5, 0.15), touch(1400, 0.4, 0.5, 0.5), touch(1600, 0.5, 0.5, 0.85), hover(1700)];
        assert!(done(Step::Pressure, &began(), &stroke, 1700));
        assert!(done(Step::Pressure, &began(), &stroke[..4], 1650), "done while still down");
        // nearest wrong gestures: hard from the first sample; light and hard in two separate strokes; hard then light
        let hard_only = [hover(1100), touch(1200, 0.3, 0.5, 0.8), touch(1400, 0.4, 0.5, 0.9), hover(1500)];
        assert!(!done(Step::Pressure, &began(), &hard_only, 2000));
        let two = [hover(1100), touch(1200, 0.3, 0.5, 0.2), hover(1300), touch(1400, 0.3, 0.5, 0.9), hover(1500)];
        assert!(!done(Step::Pressure, &began(), &two, 2000));
        let falling = [hover(1100), touch(1200, 0.3, 0.5, 0.9), touch(1300, 0.3, 0.5, 0.5), hover(1400)];
        assert!(!done(Step::Pressure, &began(), &falling, 2000));
        // before the step: the light part of a stroke already down does not count
        let start = Start { t_ms: 1000, state: Some(touch(950, 0.3, 0.5, 0.1)) };
        assert!(!done(Step::Pressure, &start, &[touch(1100, 0.4, 0.5, 0.9)], 2000));
    }

    #[test]
    fn side_button_in_hover() {
        assert!(done(Step::SideHover, &began(), &[hover(1100), side(hover(1200))], 1200));
        // nearest wrong gestures: side button while touching; side button out of range
        assert!(!done(Step::SideHover, &began(), &[side(touch(1200, 0.5, 0.5, 0.4))], 2000));
        assert!(!done(Step::SideHover, &began(), &[side(away(1200))], 2000));
        // pressed and released before the step began
        let start = Start { t_ms: 1000, state: Some(hover(950)) };
        assert!(!done(Step::SideHover, &start, &[hover(1100)], 2000));
        // still held when the step begins: that is the present, so it counts
        let start = Start { t_ms: 1000, state: Some(side(hover(950))) };
        assert!(done(Step::SideHover, &start, &[], 1000));
    }

    #[test]
    fn side_tap_holds_the_side_button_across_a_short_touch() {
        let ev = [side(hover(1100)), side(touch(1200, 0.5, 0.5, 0.4)), side(hover(1400))];
        assert!(done(Step::SideTap, &began(), &ev, 1500));
        let released_together = [side(hover(1100)), side(touch(1200, 0.5, 0.5, 0.4)), hover(1400)];
        assert!(done(Step::SideTap, &began(), &released_together, 1500), "letting go of both at once is fine");
        // nearest wrong gestures: a plain tap; the side button let go while down; held too long
        let plain = [hover(1100), touch(1200, 0.5, 0.5, 0.4), hover(1300)];
        assert!(!done(Step::SideTap, &began(), &plain, 2000));
        let let_go = [side(hover(1100)), side(touch(1200, 0.5, 0.5, 0.4)), touch(1250, 0.5, 0.5, 0.4), hover(1300)];
        assert!(!done(Step::SideTap, &began(), &let_go, 2000));
        let long = [side(hover(1100)), side(touch(1200, 0.5, 0.5, 0.4)), side(hover(1600))];
        assert!(!done(Step::SideTap, &began(), &long, 2000));
        // before the step: the touch was already down
        let start = Start { t_ms: 1000, state: Some(side(touch(950, 0.5, 0.5, 0.4))) };
        assert!(!done(Step::SideTap, &start, &[side(hover(1100))], 2000));
    }

    #[test]
    fn side_drag_moves_up_or_down_with_the_side_button_held() {
        let down = [side(hover(1100)), side(touch(1200, 0.5, 0.40, 0.4)), side(touch(1300, 0.5, 0.43, 0.4)), side(touch(1400, 0.5, 0.46, 0.4))];
        assert!(done(Step::SideDrag, &began(), &down, 1400));
        let up = [side(touch(1200, 0.5, 0.40, 0.4)), side(touch(1400, 0.5, 0.34, 0.4))];
        assert!(done(Step::SideDrag, &began(), &up, 1400));
        // nearest wrong gestures: the same drag without the side button; a sideways drag; too short
        let no_side = [touch(1200, 0.5, 0.40, 0.4), touch(1400, 0.5, 0.50, 0.4)];
        assert!(!done(Step::SideDrag, &began(), &no_side, 2000));
        let sideways = [side(touch(1200, 0.3, 0.40, 0.4)), side(touch(1400, 0.6, 0.41, 0.4))];
        assert!(!done(Step::SideDrag, &began(), &sideways, 2000));
        let short = [side(touch(1200, 0.5, 0.40, 0.4)), side(touch(1400, 0.5, 0.44, 0.4))];
        assert!(!done(Step::SideDrag, &began(), &short, 2000));
        // two short drags do not add up
        let two = [side(touch(1200, 0.5, 0.40, 0.4)), side(touch(1300, 0.5, 0.44, 0.4)), side(hover(1400)), side(touch(1500, 0.5, 0.44, 0.4)), side(touch(1600, 0.5, 0.48, 0.4))];
        assert!(!done(Step::SideDrag, &began(), &two, 2000));
        // before the step: the drag happened earlier; only its last line is known
        let start = Start { t_ms: 1000, state: Some(side(touch(950, 0.5, 0.9, 0.4))) };
        assert!(!done(Step::SideDrag, &start, &[side(touch(1100, 0.5, 0.91, 0.4)), hover(1200)], 2000));
    }

    #[test]
    fn eraser_rubs_with_the_other_end() {
        let rub = [eraser(hover(1100)), eraser(touch(1200, 0.40, 0.5, 0.4)), eraser(touch(1300, 0.44, 0.5, 0.4))];
        assert!(done(Step::Eraser, &began(), &rub, 1300));
        // nearest wrong gestures: the same rub with the tip; an eraser tap that does not move; eraser hover
        let tip = [hover(1100), touch(1200, 0.40, 0.5, 0.4), touch(1300, 0.44, 0.5, 0.4)];
        assert!(!done(Step::Eraser, &began(), &tip, 2000));
        let still = [eraser(touch(1200, 0.40, 0.5, 0.4)), eraser(touch(1300, 0.41, 0.5, 0.4)), eraser(hover(1400))];
        assert!(!done(Step::Eraser, &began(), &still, 2000));
        assert!(!done(Step::Eraser, &began(), &[eraser(hover(1100)), eraser(hover(1300))], 2000));
        // before the step: already rubbing when it began
        let start = Start { t_ms: 1000, state: Some(eraser(touch(950, 0.1, 0.5, 0.4))) };
        assert!(!done(Step::Eraser, &start, &[eraser(touch(1100, 0.2, 0.5, 0.4))], 2000));
    }

    #[test]
    fn top_button_gestures_count_only_when_new_and_of_the_right_kind() {
        let start = Start { t_ms: 1000, state: Some(top(900, 4, Top::Double)) };
        for (step, right, wrong) in [(Step::TopSingle, Top::Single, Top::Double), (Step::TopDouble, Top::Double, Top::Single), (Step::TopHold, Top::Hold, Top::Single)] {
            assert!(done(step, &start, &[top(1200, 5, right)], 1200), "{step:?}");
            // nearest wrong gesture: a new gesture of another kind
            assert!(!done(step, &start, &[top(1200, 5, wrong)], 2000), "{step:?}");
            // ...after which the right one still counts
            assert!(done(step, &start, &[top(1200, 5, wrong), top(1500, 6, right)], 2000), "{step:?}");
            // before the step: the right gesture is in the feed but its number has not gone up
            let old = Start { t_ms: 1000, state: Some(top(900, 4, right)) };
            assert!(!done(step, &old, &[top(1100, 4, right), top(1200, 4, right)], 2000), "{step:?}");
            // nothing known about the start: the first line is the baseline
            assert!(!done(step, &Start::default(), &[top(1100, 9, right)], 2000), "{step:?}");
            assert!(done(step, &Start::default(), &[top(1100, 9, right), top(1300, 10, right)], 2000), "{step:?}");
        }
    }

    #[test]
    fn zoom_is_a_double_click_then_a_side_drag_in_another_mode() {
        let start = Start { t_ms: 1000, state: Some(top(900, 2, Top::Single)) };
        let z = |p| mode(p, "zoom");
        let good = [z(top(1200, 3, Top::Double)), z(side(top(1400, 3, Top::Double))), z(side(touch(1500, 0.5, 0.40, 0.4))), z(side(touch(1700, 0.5, 0.47, 0.4)))];
        assert!(done(Step::Zoom, &start, &good, 1700));
        assert!(!done(Step::Zoom, &start, &good[..3], 1600), "not until the drag has moved");
        // nearest wrong gestures: the side drag without the double click; the double click with a plain drag;
        // the drag while still in the starting mode; the drag before the double click
        let no_click = [z(side(touch(1500, 0.5, 0.40, 0.4))), z(side(touch(1700, 0.5, 0.47, 0.4)))];
        assert!(!done(Step::Zoom, &start, &no_click, 2000));
        let plain_drag = [z(top(1200, 3, Top::Double)), z(touch(1500, 0.5, 0.40, 0.4)), z(touch(1700, 0.5, 0.47, 0.4))];
        assert!(!done(Step::Zoom, &start, &plain_drag, 2000));
        let same_mode = [top(1200, 3, Top::Double), side(touch(1500, 0.5, 0.40, 0.4)), side(touch(1700, 0.5, 0.47, 0.4))];
        assert!(!done(Step::Zoom, &start, &same_mode, 2000));
        let drag_first = [z(side(touch(1100, 0.5, 0.40, 0.4))), z(side(touch(1150, 0.5, 0.47, 0.4))), z(hover(1180)), z(top(1200, 3, Top::Double))];
        assert!(!done(Step::Zoom, &start, &drag_first, 2000));
        // before the step: the double click is older than the step
        let old = Start { t_ms: 1000, state: Some(z(top(900, 3, Top::Double))) };
        assert!(!done(Step::Zoom, &old, &good[1..], 2000));
    }

    #[test]
    fn nothing_received_means_nothing_done() {
        for step in Step::ALL {
            assert!(!done(step, &Start::default(), &[], 0), "{step:?}");
            assert!(!done(step, &began(), &[], 60_000), "{step:?}");
        }
    }

    #[test]
    fn the_limits_are_the_documented_starting_rules() {
        assert_eq!(
            LIMITS,
            Limits { hover_hold_ms: 300, tap_max_ms: 400, tap_max_travel: 0.02, light_pressure: 0.3, hard_pressure: 0.7, side_tap_max_ms: 400, drag_min_dy: 0.05, eraser_min_travel: 0.03, tick_ms: 900 }
        );
    }

    // ----- session -----

    #[test]
    fn a_session_ticks_then_advances_on_its_own() {
        let mut s = Session::new();
        assert_eq!((s.phase(), s.current()), (Phase::Waiting(0), Some(Step::Hover)));
        s.observe(&[hover(5000)], 100);
        assert_eq!(s.phase(), Phase::Waiting(0));
        s.observe(&[], 399);
        assert_eq!(s.phase(), Phase::Waiting(0));
        s.observe(&[], 400);
        assert_eq!(s.phase(), Phase::Ticked { step: 0, at_ms: 400 });
        assert_eq!(s.current(), Some(Step::Hover), "the ticked step stays on screen");
        assert_eq!(s.results()[0], Some(Outcome::Passed));
        s.observe(&[], 1299);
        assert!(matches!(s.phase(), Phase::Ticked { .. }));
        s.observe(&[], 1300);
        assert_eq!((s.phase(), s.current()), (Phase::Waiting(1), Some(Step::Tap)));
    }

    #[test]
    fn what_the_pen_did_before_a_step_or_during_the_tick_does_not_count_for_the_next_step() {
        let mut s = Session::new();
        // a full tap while Hover is waiting, and hover is then detected
        s.observe(&[hover(5000), touch(5050, 0.5, 0.5, 0.4), hover(5100)], 100);
        s.observe(&[], 400);
        assert!(matches!(s.phase(), Phase::Ticked { step: 0, .. }));
        // another tap while the tick is up
        s.observe(&[touch(5500, 0.5, 0.5, 0.4), hover(5600)], 700);
        s.observe(&[], 1300);
        assert_eq!(s.phase(), Phase::Waiting(1));
        s.observe(&[], 3000);
        assert_eq!(s.phase(), Phase::Waiting(1), "neither earlier tap passes the Tap step");
        s.observe(&[touch(8000, 0.5, 0.5, 0.4), hover(8100)], 3200);
        assert!(matches!(s.phase(), Phase::Ticked { step: 1, .. }));
    }

    #[test]
    fn skip_back_and_restart() {
        let mut s = Session::new();
        assert!(!s.can_go_back());
        s.back(0);
        assert_eq!(s.phase(), Phase::Waiting(0));
        s.skip(10);
        assert_eq!((s.phase(), s.results()[0]), (Phase::Waiting(1), Some(Outcome::Skipped)));
        assert!(s.can_go_back());
        s.back(20);
        assert_eq!((s.phase(), s.results()[0]), (Phase::Waiting(0), None), "going back clears the step to be done again");
        // skipping while a tick is up keeps the pass
        s.observe(&[hover(100)], 30);
        s.observe(&[], 400);
        assert!(matches!(s.phase(), Phase::Ticked { step: 0, .. }));
        s.skip(410);
        assert_eq!((s.phase(), s.results()[0]), (Phase::Waiting(1), Some(Outcome::Passed)));
        for _ in 1..Step::ALL.len() {
            s.skip(500);
        }
        assert_eq!((s.phase(), s.current()), (Phase::Summary, None));
        assert_eq!((s.count(Outcome::Passed), s.count(Outcome::Skipped)), (1, 10));
        s.skip(600);
        assert_eq!(s.phase(), Phase::Summary);
        s.back(700);
        assert_eq!((s.phase(), s.results()[10]), (Phase::Waiting(10), None));
        s.restart(800);
        assert_eq!(s.phase(), Phase::Waiting(0));
        assert!(s.results().iter().all(Option::is_none));
    }

    #[test]
    fn coming_back_to_the_page_starts_the_step_again_without_what_happened_while_away() {
        let mut s = Session::new();
        s.jump(1, 0);
        s.observe(&[hover(4000)], 10);
        // away: a tap happens; only its last line is handed over on return
        s.resume(Some(hover(4300)), 500);
        assert_eq!(s.phase(), Phase::Waiting(1));
        s.observe(&[], 2000);
        assert_eq!(s.phase(), Phase::Waiting(1));
        s.observe(&[touch(6000, 0.5, 0.5, 0.4), hover(6100)], 2300);
        assert!(matches!(s.phase(), Phase::Ticked { step: 1, .. }));
        // away while the tick is up: the next step is showing on return
        s.resume(None, 2400);
        assert_eq!(s.phase(), Phase::Waiting(2));
    }

    // ----- the synthetic recordings under fixtures/live/ -----

    fn recording(name: &str) -> Vec<PenLive> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/live").join(name);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        text.lines().map(|l| PenLive::from_line(l).unwrap_or_else(|e| panic!("{name}: {e}: {l}"))).collect()
    }

    #[test]
    fn each_synthetic_recording_passes_its_step_and_only_the_steps_its_gesture_contains() {
        use Step::*;
        // Some gestures contain others: holding the side button over the screen before a side tap is also
        // "side button in hover", and so on. Everything else must stay NotYet.
        let also: [(Step, &[Step]); 11] = [
            (Hover, &[]),
            (Tap, &[]),
            (Pressure, &[]),
            (SideHover, &[Hover]),
            (SideTap, &[Hover, SideHover]),
            (SideDrag, &[Hover, SideHover]),
            (Eraser, &[]),
            (TopSingle, &[]),
            (TopDouble, &[]),
            (TopHold, &[]),
            (Zoom, &[Hover, SideHover, SideDrag, TopDouble]),
        ];
        for (step, contained) in also {
            let lines = recording(&format!("synthetic-{}.jsonl", step.key()));
            // The first line is the state before anything happens; the rest is what the step sees.
            let start = Start { t_ms: lines[0].t_ms, state: Some(lines[0].clone()) };
            let now = lines.last().unwrap().t_ms;
            let passed: Vec<Step> = Step::ALL.into_iter().filter(|s| done(*s, &start, &lines[1..], now)).collect();
            let mut expected: Vec<Step> = contained.iter().copied().chain([step]).collect();
            expected.sort_by_key(|s| Step::ALL.iter().position(|a| a == s));
            assert_eq!(passed, expected, "synthetic-{}.jsonl", step.key());
            // Events from before the step do not count: with the whole recording in the past, nothing passes.
            let after = Start { t_ms: now, state: lines.last().cloned() };
            assert!(Step::ALL.into_iter().all(|s| !done(s, &after, &[], now + 10_000)), "synthetic-{}.jsonl replayed as history", step.key());
        }
    }

    /// Play a recording into a session on a simulated clock, 10 ms at a time, as the page would.
    fn play(session: &mut Session, lines: &[PenLive], skip: &[Step]) {
        let t0 = lines[0].t_ms;
        let end = lines.last().unwrap().t_ms - t0 + 2000;
        let mut next = 0;
        for now in (0..=end).step_by(10) {
            let from = next;
            while next < lines.len() && lines[next].t_ms - t0 <= now {
                next += 1;
            }
            session.observe(&lines[from..next], now);
            if let (Phase::Waiting(_), Some(step)) = (session.phase(), session.current()) {
                if skip.contains(&step) {
                    session.skip(now);
                }
            }
        }
    }

    #[test]
    fn the_synthetic_full_run_passes_every_step_in_order() {
        let lines = recording("synthetic-full-run.jsonl");
        let mut s = Session::new();
        play(&mut s, &lines, &[]);
        assert_eq!(s.phase(), Phase::Summary);
        assert_eq!(s.results(), vec![Some(Outcome::Passed); 11]);
    }

    #[test]
    fn skipped_steps_in_the_full_run_stay_skipped_and_do_not_pass_their_neighbours_early() {
        let lines = recording("synthetic-full-run.jsonl");
        let mut s = Session::new();
        let skipped = [Step::Tap, Step::SideTap, Step::TopHold];
        play(&mut s, &lines, &skipped);
        assert_eq!(s.phase(), Phase::Summary);
        for (step, result) in Step::ALL.iter().zip(s.results()) {
            let want = if skipped.contains(step) { Outcome::Skipped } else { Outcome::Passed };
            assert_eq!(*result, Some(want), "{step:?}");
        }
        assert_eq!((s.count(Outcome::Passed), s.count(Outcome::Skipped)), (8, 3));
    }

    #[test]
    fn a_break_in_the_feed_forgets_what_was_known_and_keeps_the_results() {
        // Hover: one hovering line, then the feed breaks off before the 300 ms are up. Time alone must not pass it.
        let mut s = Session::new();
        s.observe(&[hover(5000)], 100);
        s.interrupt(200);
        s.observe(&[], 5000);
        assert_eq!(s.phase(), Phase::Waiting(0), "a stale line is not a hover");
        s.observe(&[hover(90_000)], 5100);
        s.observe(&[], 5400);
        assert!(matches!(s.phase(), Phase::Ticked { step: 0, .. }), "hovering after the feed is back counts");

        // Top button: the service restarted and counts gestures from zero again.
        let mut s = Session::new();
        s.observe(&[top(1000, 7, Top::Double)], 0);
        s.jump(7, 10);
        s.interrupt(20);
        s.observe(&[at(50, |_| {})], 100);
        assert_eq!(s.phase(), Phase::Waiting(7), "the first line after a break is the baseline");
        s.observe(&[top(400, 1, Top::Single)], 500);
        assert!(matches!(s.phase(), Phase::Ticked { step: 7, .. }), "1 is new although the old count was 7");
        assert_eq!(s.results()[7], Some(Outcome::Passed));
        // A break while the tick is up does not undo it.
        s.interrupt(600);
        assert!(matches!(s.phase(), Phase::Ticked { step: 7, .. }));
        assert_eq!(s.results()[7], Some(Outcome::Passed));
    }

    #[test]
    fn a_long_step_keeps_a_bounded_number_of_lines_and_still_detects() {
        let mut s = Session::new();
        s.jump(1, 0);
        let mut t = 10_000;
        for chunk in 0..6 {
            let lines: Vec<PenLive> = (0..1000).map(|i| at(t + i * 16, |p| p.x = 0.2 + (i % 50) as f32 * 0.01)).collect();
            t += 16_000;
            s.observe(&lines, chunk * 16_000);
            assert!(s.events.len() <= STEP_EVENTS_CAP);
        }
        assert_eq!(s.phase(), Phase::Waiting(1));
        s.observe(&[touch(t, 0.5, 0.5, 0.4), hover(t + 100)], 96_100);
        assert!(matches!(s.phase(), Phase::Ticked { step: 1, .. }));
    }
}
