//! The Trainer: the pen's gestures in the order `docs/PEN.md` teaches them and, for each, a detector over the
//! live pen feed. Pure: detectors read a time-ordered slice of `PenLive` and a clock value; `Session` is a state
//! machine driven by `observe` and `tick` with the time passed in. Nothing here reads a socket or draws.
//!
//! No mode name is written here. A step that switches mode is done when `mode` differs from its value when the
//! step began; a step that belongs to the other mode needs `mode` to differ from the default mode, whose name
//! the page takes from the config.

use crate::edit;
use facet_core::{Config, PenLive, Top};

/// Every number a detector compares against. Distances are fractions of the screen (`PenLive::x`/`y`),
/// pressure is a fraction of the pen's range (after the tip-feel curve), times are milliseconds.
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
    /// Pan: the tip moves more than this from where it landed.
    pub pan_min_travel: f32,
    /// Zoom with the side button: the tip moves up or down more than this while the button is held.
    pub drag_min_dy: f32,
    /// Zoom with the eraser end: it moves more than this while touching.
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
    pan_min_travel: 0.05,
    drag_min_dy: 0.05,
    eraser_min_travel: 0.05,
    tick_ms: 900,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Hover,
    Tap,
    Pressure,
    SideTap,
    SideDouble,
    Pan,
    SideZoom,
    EraserZoom,
    SideDoubleBack,
    TopDouble,
    TopHold,
}

/// The words a step's instruction borrows from the config, so a renamed mode or a rebound button reads right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names {
    /// The default mode's label.
    pub home: String,
    /// The label of the mode a side double-click switches to from the default mode.
    pub other: String,
    /// What the top button's double click and hold do in the default mode, as sentences without the full stop.
    pub top_double: String,
    pub top_hold: String,
}

impl Names {
    pub fn from_config(cfg: &Config) -> Names {
        let label = |name: &str| cfg.modes.get(name).and_then(|m| m.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| name.to_string());
        let home = cfg.mode(&cfg.default_mode);
        // Where the side double-click goes; else a mode whose tip pans; else any other mode.
        let other = edit::Gesture::SideDouble
            .goto(home)
            .map(str::to_string)
            .or_else(|| cfg.modes.iter().find(|(n, m)| **n != cfg.default_mode && edit::never_clicks(m)).map(|(n, _)| n.clone()))
            .or_else(|| cfg.modes.keys().find(|n| **n != cfg.default_mode).cloned());
        Names {
            home: label(&cfg.default_mode),
            other: other.map(|n| label(&n)).unwrap_or_else(|| "the other mode".to_string()),
            top_double: edit::describe(edit::Gesture::Double.trigger(home), label),
            top_hold: edit::describe(edit::Gesture::Hold.trigger(home), label),
        }
    }
}

impl Step {
    pub const ALL: [Step; 11] = [
        Step::Hover,
        Step::Tap,
        Step::Pressure,
        Step::SideTap,
        Step::SideDouble,
        Step::Pan,
        Step::SideZoom,
        Step::EraserZoom,
        Step::SideDoubleBack,
        Step::TopDouble,
        Step::TopHold,
    ];

    /// Also the name of the step's recordings under `fixtures/live/`.
    pub fn key(self) -> &'static str {
        match self {
            Step::Hover => "hover",
            Step::Tap => "tap",
            Step::Pressure => "pressure",
            Step::SideTap => "side-tap",
            Step::SideDouble => "side-double",
            Step::Pan => "nav-pan",
            Step::SideZoom => "nav-side-zoom",
            Step::EraserZoom => "nav-eraser-zoom",
            Step::SideDoubleBack => "side-double-back",
            Step::TopDouble => "top-double",
            Step::TopHold => "top-hold",
        }
    }

    /// The clip's directory under `assets/trainer/`. Switching back is the same gesture as switching, so the two
    /// steps share one clip.
    pub fn clip(self) -> &'static str {
        match self {
            Step::SideDoubleBack => Step::SideDouble.key(),
            other => other.key(),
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
            Step::SideTap => "Side button + tap",
            Step::SideDouble => "Side button: double click",
            Step::Pan => "Pan with the tip",
            Step::SideZoom => "Zoom with the side button",
            Step::EraserZoom => "Zoom with the eraser end",
            Step::SideDoubleBack => "Side button: double click back",
            Step::TopDouble => "Top button: double click",
            Step::TopHold => "Top button: hold",
        }
    }

    /// Plain words: what to do with the pen, and what it does.
    pub fn instruction(self, n: &Names) -> String {
        let (home, other) = (&n.home, &n.other);
        match self {
            Step::Hover => "Hold the tip just above the screen without touching it.".to_string(),
            Step::Tap => format!("Tap the screen once with the tip. In {home} that is a click."),
            Step::Pressure => "Draw a line: start lightly, then press hard.".to_string(),
            Step::SideTap => "Hold the side button and tap the screen: a right click.".to_string(),
            Step::SideDouble => format!("Hold the tip above the screen and click the side button twice, quickly. The pen switches to {other}."),
            Step::Pan => format!("In {other}, drag the tip across the screen. The page follows the pen and nothing is clicked."),
            Step::SideZoom => format!("In {other}, press the side button during a drag and move up or down. The drag zooms; let go and it pans again."),
            Step::EraserZoom => format!("In {other}, turn the pen over and swipe the eraser end up or down. Up zooms in, down zooms out."),
            Step::SideDoubleBack => format!("Click the side button twice again, with the tip above the screen. The pen is back in {home}."),
            Step::TopDouble => format!("Click the top button twice, quickly. In {home}: {}.", lower_first(&n.top_double)),
            Step::TopHold => format!("Press the top button and hold it for a second. In {home}: {}.", lower_first(&n.top_hold)),
        }
    }

    /// True for the steps done in the other mode: they need `mode` to differ from the default mode.
    pub fn away_from_home(self) -> bool {
        matches!(self, Step::Pan | Step::SideZoom | Step::EraserZoom)
    }

    /// True for the steps that use the top button, which needs the pen's Bluetooth link.
    pub fn top_button(self) -> bool {
        matches!(self, Step::TopDouble | Step::TopHold)
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Done,
    NotYet,
}

/// What was known when a step began. `state` is the last line received before it (None: nothing yet);
/// `t_ms` is that moment on the feed's clock; `home` is the default mode's name, when known.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Start {
    pub t_ms: u64,
    pub state: Option<PenLive>,
    pub home: Option<String>,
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

/// Two side-button presses in hover since the step began, and then a mode that is not the one the step began
/// in. The mode is compared with its own earlier value, never with a name.
fn side_double_switched(start: &Start, events: &[PenLive]) -> bool {
    let Some(began_in) = start.state.as_ref().or(events.first()).map(|s| s.mode.as_str()) else { return false };
    // With nothing known about the start, a button that is down in the first line is taken to be older.
    let mut was_down = start.state.as_ref().map_or(true, |s| s.side);
    let mut presses = 0;
    for e in events {
        if e.side && !was_down && e.in_range && !e.touching {
            presses += 1;
        }
        was_down = e.side;
        if presses >= 2 && e.mode != began_in {
            return true;
        }
    }
    false
}

/// What a gesture asked the desktop session to do since the step began: (window to open, command to run).
/// None: nothing was asked (the gesture is not bound to `open` or `run`, or has not happened).
pub fn session_request(start: &Start, events: &[PenLive]) -> Option<(Option<String>, Option<String>)> {
    let (base, from) = match &start.state {
        Some(s) => (s.session_seq, 0),
        None => (events.first()?.session_seq, 1),
    };
    events.iter().skip(from).find(|e| e.session_seq > base).map(|e| (e.session_open.clone(), e.session_run.clone()))
}

/// Has `step` been done? `events` are the lines received since the step began, oldest first; `now_ms` is
/// the present on the feed's clock (a pen held still sends no lines, so time has to come from outside).
pub fn detect(step: Step, start: &Start, events: &[PenLive], now_ms: u64) -> Verdict {
    let l = LIMITS;
    // "Not in the default mode", for the steps that are done in the other one. Unknown default: never.
    let away = |e: &PenLive| start.home.as_deref().is_some_and(|home| e.mode != home);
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
        Step::SideTap => strokes(start, events).iter().any(|s| s.length_ms().is_some_and(|ms| ms < l.side_tap_max_ms) && s.samples.iter().all(|e| e.side)),
        Step::SideDouble | Step::SideDoubleBack => side_double_switched(start, events),
        Step::Pan => strokes(start, events).iter().any(|s| s.samples.iter().all(|e| !e.side && !e.eraser && away(e)) && s.travel() > l.pan_min_travel),
        Step::SideZoom => side_drag(events, |e| away(e) && !e.eraser) > l.drag_min_dy,
        Step::EraserZoom => strokes(start, events).iter().any(|s| s.samples.iter().all(|e| e.eraser && away(e)) && s.travel() > l.eraser_min_travel),
        Step::TopDouble => top_gesture(start, events, Top::Double).is_some(),
        Step::TopHold => top_gesture(start, events, Top::Hold).is_some(),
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
    /// The default mode's name, from the config.
    home: Option<String>,
}

impl Session {
    pub fn new() -> Session {
        Session { phase: Phase::Waiting(0), results: vec![None; Step::ALL.len()], start: Start::default(), events: Vec::new(), last: None, home: None }
    }

    /// Tell the session which mode is the default one (the config's `default_mode`). The steps done in the
    /// other mode cannot pass until it is known.
    pub fn set_home(&mut self, home: Option<&str>) {
        if self.home.as_deref() != home {
            self.home = home.map(str::to_string);
            self.start.home = self.home.clone();
        }
    }

    /// What the gesture of the step that is showing asked the desktop session to do, if anything.
    pub fn session_request(&self) -> Option<(Option<String>, Option<String>)> {
        session_request(&self.start, &self.events)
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
        self.start = Start { t_ms: self.feed_now(now_ms), state: self.last.as_ref().map(|(l, _)| l.clone()), home: self.home.clone() };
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
            self.start = Start { t_ms: dropped.t_ms, state: Some(dropped), home: self.home.clone() };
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

    /// Made-up mode names: no detector may depend on what the modes are called.
    const HOME: &str = "home-mode";
    const OTHER: &str = "other-mode";

    /// A line at `t_ms`, hovering at the middle of the screen in the default mode, changed by `f`.
    pub fn at(t_ms: u64, f: impl FnOnce(&mut PenLive)) -> PenLive {
        let mut p = PenLive { t_ms, in_range: true, x: 0.5, y: 0.5, mode: HOME.into(), ..Default::default() };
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
    /// The same line in the other mode.
    fn o(mut p: PenLive) -> PenLive {
        p.mode = OTHER.into();
        p
    }
    /// The step began at t = 1000 with the pen out of range, in the default mode.
    fn began() -> Start {
        Start { t_ms: 1000, state: Some(away(900)), home: Some(HOME.into()) }
    }
    /// ...or in the other mode.
    fn began_other() -> Start {
        Start { t_ms: 1000, state: Some(o(away(900))), home: Some(HOME.into()) }
    }
    fn done(step: Step, start: &Start, events: &[PenLive], now: u64) -> bool {
        detect(step, start, events, now) == Verdict::Done
    }

    #[test]
    fn the_steps_their_keys_and_their_clips() {
        assert_eq!(Step::ALL.len(), 11);
        let keys: Vec<_> = Step::ALL.iter().map(|s| s.key()).collect();
        assert_eq!(keys, ["hover", "tap", "pressure", "side-tap", "side-double", "nav-pan", "nav-side-zoom", "nav-eraser-zoom", "side-double-back", "top-double", "top-hold"]);
        let names = Names { home: "Home".into(), other: "Other".into(), top_double: "Opens the pen panel".into(), top_hold: "Presses Print".into() };
        for s in Step::ALL {
            assert_eq!(Step::from_key(s.key()), Some(s));
            assert!(!s.title().is_empty() && s.instruction(&names).ends_with('.'));
            assert_eq!(s.clip() == s.key(), s != Step::SideDoubleBack, "only switching back borrows a clip");
        }
        assert_eq!(Step::SideDoubleBack.clip(), Step::SideDouble.clip());
        assert_eq!(Step::ALL.iter().filter(|s| s.away_from_home()).count(), 3);
        assert_eq!(Step::ALL.iter().filter(|s| s.top_button()).count(), 2);
        assert!(Step::SideDouble.instruction(&names).ends_with("The pen switches to Other."));
        assert!(Step::SideDoubleBack.instruction(&names).ends_with("The pen is back in Home."));
        assert!(Step::Pan.instruction(&names).starts_with("In Other, "));
        assert_eq!(Step::TopDouble.instruction(&names), "Click the top button twice, quickly. In Home: opens the pen panel.");
        assert_eq!(Step::TopHold.instruction(&names), "Press the top button and hold it for a second. In Home: presses Print.");
    }

    #[test]
    fn the_words_come_from_the_config() {
        let cfg = Config::default();
        let n = Names::from_config(&cfg);
        let label = |name: &str| cfg.modes[name].label.clone().unwrap_or_else(|| name.to_string());
        let other = edit::Gesture::SideDouble.goto(cfg.mode(&cfg.default_mode)).expect("the default config switches on a side double-click");
        assert_eq!((n.home.clone(), n.other.clone()), (label(&cfg.default_mode), label(other)));
        assert_eq!((n.top_double.as_str(), n.top_hold.as_str()), ("Opens the pen panel", "Presses Print"));
        // A config that names its modes differently and binds nothing still reads sensibly.
        let custom = Config::parse("version = 1\ndefault_mode = \"draw\"\n[modes.draw]\n[modes.hand]\nlabel = \"Hand\"\ntip_drag = \"scroll\"\n").unwrap();
        let n = Names::from_config(&custom);
        assert_eq!((n.home.as_str(), n.other.as_str(), n.top_double.as_str()), ("draw", "Hand", "Nothing"));
        let single = Config::parse("version = 1\ndefault_mode = \"draw\"\n[modes.draw]\n").unwrap();
        assert_eq!(Names::from_config(&single).other, "the other mode");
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
        let start = Start { t_ms: 3000, state: Some(away(2500)), home: Some(HOME.into()) };
        assert!(!done(Step::Hover, &start, &[], 9000));
        // already hovering when the step begins: the 300 ms run from the start, not from the older line
        let start = Start { t_ms: 3000, state: Some(hover(1000)), home: Some(HOME.into()) };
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
        let start = Start { t_ms: 1000, state: Some(touch(950, 0.5, 0.5, 0.4)), home: Some(HOME.into()) };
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
        let start = Start { t_ms: 1000, state: Some(touch(950, 0.3, 0.5, 0.1)), home: Some(HOME.into()) };
        assert!(!done(Step::Pressure, &start, &[touch(1100, 0.4, 0.5, 0.9)], 2000));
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
        let start = Start { t_ms: 1000, state: Some(side(touch(950, 0.5, 0.5, 0.4))), home: Some(HOME.into()) };
        assert!(!done(Step::SideTap, &start, &[side(hover(1100))], 2000));
    }

    #[test]
    fn a_side_double_click_in_hover_that_changes_the_mode() {
        let click = |t: u64, p: fn(PenLive) -> PenLive| [p(side(hover(t))), p(hover(t + 120))];
        let same = |p: PenLive| p;
        let mut good: Vec<PenLive> = vec![hover(1100)];
        good.extend(click(1200, same));
        good.extend(click(1450, same));
        good.push(o(hover(1600)));
        assert!(done(Step::SideDouble, &began(), &good, 1600));
        assert!(!done(Step::SideDouble, &began(), &good[..5], 1600), "not until the mode has changed");
        // The same gesture the other way round is the same detector: it compares the mode with its value at the start.
        let back: Vec<PenLive> = good.iter().cloned().map(|p| if p.mode == HOME { o(p) } else { at(p.t_ms, |_| {}) }).collect();
        assert!(done(Step::SideDoubleBack, &began_other(), &back, 1600));
        assert!(done(Step::SideDouble, &began_other(), &back, 1600));
        // nearest wrong gestures: one click and a mode change (a top-button switch); two clicks and no change;
        // two presses with the tip on the screen; the change before the second click
        let mut one: Vec<PenLive> = vec![hover(1100)];
        one.extend(click(1200, same));
        one.push(o(hover(1600)));
        assert!(!done(Step::SideDouble, &began(), &one, 2000));
        assert!(!done(Step::SideDouble, &began(), &good[..5], 9000));
        let touching = [side(touch(1200, 0.5, 0.5, 0.4)), touch(1300, 0.5, 0.5, 0.4), side(touch(1400, 0.5, 0.5, 0.4)), touch(1500, 0.5, 0.5, 0.4), o(hover(1600))];
        assert!(!done(Step::SideDouble, &began(), &touching, 2000));
        let early = [side(hover(1200)), hover(1300), o(hover(1350)), at(1400, |_| {}), side(hover(1450)), hover(1500)];
        assert!(!done(Step::SideDouble, &began(), &early, 2000));
        // out of range is not hovering
        let far = [side(away(1200)), away(1300), side(away(1400)), away(1500), o(away(1600))];
        assert!(!done(Step::SideDouble, &began(), &far, 2000));
        // before the step: the first click is older than the step, and the button was still down when it began
        let held = Start { t_ms: 1000, state: Some(side(hover(950))), home: Some(HOME.into()) };
        assert!(!done(Step::SideDouble, &held, &[hover(1050), side(hover(1200)), hover(1300), o(hover(1400))], 2000));
        // nothing known about the start: the first line is the baseline for the mode and the button
        let unknown = Start::default();
        assert!(!done(Step::SideDouble, &unknown, &[o(side(hover(1100))), o(hover(1200)), o(side(hover(1300))), o(hover(1400))], 2000));
        let mut fresh: Vec<PenLive> = vec![hover(1100)];
        fresh.extend(click(1200, same));
        fresh.extend(click(1450, same));
        fresh.push(o(hover(1600)));
        assert!(done(Step::SideDouble, &unknown, &fresh, 2000), "needs no default mode to be known");
    }

    #[test]
    fn pan_is_a_bare_tip_drag_outside_the_default_mode() {
        let drag = [o(hover(1100)), o(touch(1200, 0.5, 0.40, 0.4)), o(touch(1300, 0.5, 0.43, 0.4)), o(touch(1400, 0.5, 0.47, 0.4))];
        assert!(done(Step::Pan, &began_other(), &drag, 1400));
        let sideways = [o(touch(1200, 0.30, 0.5, 0.4)), o(touch(1400, 0.37, 0.5, 0.4))];
        assert!(done(Step::Pan, &began_other(), &sideways, 1400), "any direction pans");
        // nearest wrong gestures: the same drag in the default mode (that draws); with the side button (that
        // zooms); with the eraser end; too short; two short drags
        let drawing: Vec<PenLive> = drag.iter().map(|p| at(p.t_ms, |q| *q = PenLive { mode: HOME.into(), ..p.clone() })).collect();
        assert!(!done(Step::Pan, &began(), &drawing, 2000));
        let with_side: Vec<PenLive> = drag.iter().cloned().map(side).collect();
        assert!(!done(Step::Pan, &began_other(), &with_side, 2000));
        let pressed_midway = [o(touch(1200, 0.5, 0.40, 0.4)), o(side(touch(1300, 0.5, 0.44, 0.4))), o(touch(1400, 0.5, 0.48, 0.4))];
        assert!(!done(Step::Pan, &began_other(), &pressed_midway, 2000));
        let flipped: Vec<PenLive> = drag.iter().cloned().map(eraser).collect();
        assert!(!done(Step::Pan, &began_other(), &flipped, 2000));
        let short = [o(touch(1200, 0.5, 0.40, 0.4)), o(touch(1400, 0.5, 0.44, 0.4))];
        assert!(!done(Step::Pan, &began_other(), &short, 2000));
        let two = [o(touch(1200, 0.5, 0.40, 0.4)), o(touch(1300, 0.5, 0.44, 0.4)), o(hover(1400)), o(touch(1500, 0.5, 0.44, 0.4)), o(touch(1600, 0.5, 0.48, 0.4))];
        assert!(!done(Step::Pan, &began_other(), &two, 2000));
        // before the step: the drag was already down when it began
        let start = Start { t_ms: 1000, state: Some(o(touch(950, 0.5, 0.2, 0.4))), home: Some(HOME.into()) };
        assert!(!done(Step::Pan, &start, &[o(touch(1100, 0.5, 0.6, 0.4)), o(hover(1200))], 2000));
        // the default mode is not known: the step cannot be judged
        let no_home = Start { home: None, ..began_other() };
        assert!(!done(Step::Pan, &no_home, &drag, 2000));
    }

    #[test]
    fn side_zoom_moves_up_or_down_with_the_side_button_held_outside_the_default_mode() {
        // the button goes down in the middle of a pan
        let mid = [o(touch(1200, 0.5, 0.40, 0.4)), o(touch(1300, 0.5, 0.46, 0.4)), o(side(touch(1400, 0.5, 0.46, 0.4))), o(side(touch(1500, 0.5, 0.52, 0.4)))];
        assert!(done(Step::SideZoom, &began_other(), &mid, 1500));
        assert!(!done(Step::SideZoom, &began_other(), &mid[..3], 1450), "the pan before the button does not count");
        // the button is already held when the tip lands
        let held = [o(side(hover(1100))), o(side(touch(1200, 0.5, 0.40, 0.4))), o(side(touch(1400, 0.5, 0.34, 0.4)))];
        assert!(done(Step::SideZoom, &began_other(), &held, 1400));
        // nearest wrong gestures: the same in the default mode (a right drag); a pan without the button; a
        // sideways drag; too short; the eraser end; two short stretches
        let right_drag = [side(touch(1200, 0.5, 0.40, 0.4)), side(touch(1400, 0.5, 0.50, 0.4))];
        assert!(!done(Step::SideZoom, &began(), &right_drag, 2000));
        let no_side = [o(touch(1200, 0.5, 0.40, 0.4)), o(touch(1400, 0.5, 0.50, 0.4))];
        assert!(!done(Step::SideZoom, &began_other(), &no_side, 2000));
        let sideways = [o(side(touch(1200, 0.3, 0.40, 0.4))), o(side(touch(1400, 0.6, 0.41, 0.4)))];
        assert!(!done(Step::SideZoom, &began_other(), &sideways, 2000));
        let short = [o(side(touch(1200, 0.5, 0.40, 0.4))), o(side(touch(1400, 0.5, 0.44, 0.4)))];
        assert!(!done(Step::SideZoom, &began_other(), &short, 2000));
        let flipped = [o(eraser(side(touch(1200, 0.5, 0.40, 0.4)))), o(eraser(side(touch(1400, 0.5, 0.50, 0.4))))];
        assert!(!done(Step::SideZoom, &began_other(), &flipped, 2000));
        let two = [o(side(touch(1200, 0.5, 0.40, 0.4))), o(side(touch(1300, 0.5, 0.44, 0.4))), o(touch(1400, 0.5, 0.44, 0.4)), o(side(touch(1500, 0.5, 0.44, 0.4))), o(side(touch(1600, 0.5, 0.48, 0.4)))];
        assert!(!done(Step::SideZoom, &began_other(), &two, 2000));
        // before the step: the drag happened earlier; only its last line is known
        let start = Start { t_ms: 1000, state: Some(o(side(touch(950, 0.5, 0.9, 0.4)))), home: Some(HOME.into()) };
        assert!(!done(Step::SideZoom, &start, &[o(side(touch(1100, 0.5, 0.91, 0.4))), o(hover(1200))], 2000));
    }

    #[test]
    fn eraser_zoom_swipes_the_other_end_outside_the_default_mode() {
        let swipe = [o(eraser(hover(1100))), o(eraser(touch(1200, 0.5, 0.50, 0.4))), o(eraser(touch(1300, 0.5, 0.44, 0.4)))];
        assert!(done(Step::EraserZoom, &began_other(), &swipe, 1300));
        let right = [o(eraser(touch(1200, 0.40, 0.5, 0.4))), o(eraser(touch(1300, 0.46, 0.5, 0.4)))];
        assert!(done(Step::EraserZoom, &began_other(), &right, 1300), "right zooms in too");
        // nearest wrong gestures: the same swipe in the default mode (that erases); with the tip; an eraser
        // tap that does not move; eraser hover
        let erasing = [eraser(touch(1200, 0.5, 0.50, 0.4)), eraser(touch(1300, 0.5, 0.40, 0.4))];
        assert!(!done(Step::EraserZoom, &began(), &erasing, 2000));
        let tip = [o(hover(1100)), o(touch(1200, 0.5, 0.50, 0.4)), o(touch(1300, 0.5, 0.40, 0.4))];
        assert!(!done(Step::EraserZoom, &began_other(), &tip, 2000));
        let still = [o(eraser(touch(1200, 0.40, 0.5, 0.4))), o(eraser(touch(1300, 0.41, 0.5, 0.4))), o(eraser(hover(1400)))];
        assert!(!done(Step::EraserZoom, &began_other(), &still, 2000));
        assert!(!done(Step::EraserZoom, &began_other(), &[o(eraser(hover(1100))), o(eraser(hover(1300)))], 2000));
        // before the step: already swiping when it began
        let start = Start { t_ms: 1000, state: Some(o(eraser(touch(950, 0.5, 0.1, 0.4)))), home: Some(HOME.into()) };
        assert!(!done(Step::EraserZoom, &start, &[o(eraser(touch(1100, 0.5, 0.3, 0.4)))], 2000));
    }

    #[test]
    fn top_button_gestures_count_only_when_new_and_of_the_right_kind() {
        let start = Start { t_ms: 1000, state: Some(top(900, 4, Top::Single)), home: Some(HOME.into()) };
        for (step, right, wrong) in [(Step::TopDouble, Top::Double, Top::Single), (Step::TopHold, Top::Hold, Top::Double)] {
            assert!(done(step, &start, &[top(1200, 5, right)], 1200), "{step:?}");
            // nearest wrong gesture: a new gesture of another kind
            assert!(!done(step, &start, &[top(1200, 5, wrong)], 2000), "{step:?}");
            // ...after which the right one still counts
            assert!(done(step, &start, &[top(1200, 5, wrong), top(1500, 6, right)], 2000), "{step:?}");
            // before the step: the right gesture is in the feed but its number has not gone up
            let old = Start { t_ms: 1000, state: Some(top(900, 4, right)), home: None };
            assert!(!done(step, &old, &[top(1100, 4, right), top(1200, 4, right)], 2000), "{step:?}");
            // nothing known about the start: the first line is the baseline
            assert!(!done(step, &Start::default(), &[top(1100, 9, right)], 2000), "{step:?}");
            assert!(done(step, &Start::default(), &[top(1100, 9, right), top(1300, 10, right)], 2000), "{step:?}");
            // the top button works in either mode
            assert!(done(step, &began_other(), &[o(top(1200, 1, right))], 1200), "{step:?}");
        }
    }

    #[test]
    fn a_gesture_bound_to_open_or_run_is_seen_as_a_session_request() {
        let asked = |t: u64, seq: u64, open: Option<&str>, run: Option<&str>| {
            at(t, |p| {
                p.session_seq = seq;
                p.session_open = open.map(str::to_string);
                p.session_run = run.map(str::to_string);
            })
        };
        let start = Start { t_ms: 1000, state: Some(asked(900, 2, Some("panel"), None)), home: None };
        assert_eq!(session_request(&start, &[hover(1100)]), None, "the older request is not this step's");
        assert_eq!(session_request(&start, &[asked(1100, 2, Some("panel"), None)]), None);
        assert_eq!(session_request(&start, &[hover(1100), asked(1200, 3, Some("panel"), None)]), Some((Some("panel".into()), None)));
        assert_eq!(session_request(&start, &[asked(1200, 3, None, Some("true".into()))]), Some((None, Some("true".into()))));
        // nothing known about the start: the first line is the baseline
        assert_eq!(session_request(&Start::default(), &[asked(1100, 5, Some("panel"), None)]), None);
        assert_eq!(session_request(&Start::default(), &[]), None);
        // through a session: the top double-click step sees its own request, and it is gone with the next step
        let mut s = Session::new();
        s.jump(Step::ALL.iter().position(|x| *x == Step::TopDouble).unwrap(), 0);
        s.observe(&[asked(1000, 2, Some("panel"), None)], 10);
        assert_eq!(s.session_request(), None);
        let mut both = top(1500, 1, Top::Double);
        (both.session_seq, both.session_open) = (3, Some("panel".into()));
        s.observe(&[both], 500);
        assert!(matches!(s.phase(), Phase::Ticked { .. }));
        assert_eq!(s.session_request(), Some((Some("panel".into()), None)));
        s.skip(600);
        assert_eq!(s.session_request(), None);
    }

    #[test]
    fn nothing_received_means_nothing_done() {
        for step in Step::ALL {
            assert!(!done(step, &Start::default(), &[], 0), "{step:?}");
            assert!(!done(step, &began(), &[], 60_000), "{step:?}");
            assert!(!done(step, &began_other(), &[], 60_000), "{step:?}");
        }
    }

    #[test]
    fn the_limits_are_the_documented_starting_rules() {
        assert_eq!(
            LIMITS,
            Limits { hover_hold_ms: 300, tap_max_ms: 400, tap_max_travel: 0.02, light_pressure: 0.3, hard_pressure: 0.7, side_tap_max_ms: 400, pan_min_travel: 0.05, drag_min_dy: 0.05, eraser_min_travel: 0.05, tick_ms: 900 }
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

    // ----- recordings under fixtures/live/ -----

    fn recording(name: &str) -> Vec<PenLive> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/live").join(name);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        text.lines().filter(|l| !l.trim().is_empty()).map(|l| PenLive::from_line(l).unwrap_or_else(|e| panic!("{name}: {e}: {l}"))).collect()
    }

    /// The default mode of the config the recordings were made with: the built-in default.
    fn fixture_home() -> String {
        Config::default().default_mode
    }

    /// The steps a recording passes when its first line is the state before the step and the rest is what the
    /// step sees.
    fn passed_by(lines: &[PenLive]) -> Vec<Step> {
        let start = Start { t_ms: lines[0].t_ms, state: Some(lines[0].clone()), home: Some(fixture_home()) };
        let now = lines.last().unwrap().t_ms;
        Step::ALL.into_iter().filter(|s| done(*s, &start, &lines[1..], now)).collect()
    }

    #[test]
    fn each_synthetic_recording_passes_its_step_and_only_the_steps_its_gesture_contains() {
        use Step::*;
        // Some gestures contain others: clicking the side button over the screen means hovering there, and a
        // double-click that changes the mode is the same gesture in both directions. Everything else must stay
        // NotYet.
        let also: [(Step, &[Step]); 11] = [
            (Hover, &[]),
            (Tap, &[]),
            (Pressure, &[]),
            (SideTap, &[Hover]),
            (SideDouble, &[Hover, SideDoubleBack]),
            (Pan, &[]),
            (SideZoom, &[]),
            (EraserZoom, &[]),
            (SideDoubleBack, &[Hover, SideDouble]),
            (TopDouble, &[]),
            (TopHold, &[]),
        ];
        for (step, contained) in also {
            let name = format!("synthetic-{}.jsonl", step.key());
            let lines = recording(&name);
            let mut expected: Vec<Step> = contained.iter().copied().chain([step]).collect();
            expected.sort_by_key(|s| Step::ALL.iter().position(|a| a == s));
            assert_eq!(passed_by(&lines), expected, "{name}");
            // The steps done in the other mode start there, and the switches really change the mode.
            let (first, last) = (&lines[0].mode, &lines.last().unwrap().mode);
            assert_eq!(*first != fixture_home(), step.away_from_home() || step == SideDoubleBack, "{name} starts in the right mode");
            assert_eq!(first != last, matches!(step, SideDouble | SideDoubleBack), "{name}");
            // Events from before the step do not count: with the whole recording in the past, nothing passes.
            let now = lines.last().unwrap().t_ms;
            let after = Start { t_ms: now, state: lines.last().cloned(), home: Some(fixture_home()) };
            assert!(Step::ALL.into_iter().all(|s| !done(s, &after, &[], now + 10_000)), "{name} replayed as history");
        }
        // The top double-click recording also asks the session for the panel, as the default config binds it.
        let lines = recording("synthetic-top-double.jsonl");
        let start = Start { t_ms: lines[0].t_ms, state: Some(lines[0].clone()), home: None };
        assert_eq!(session_request(&start, &lines[1..]).and_then(|r| r.0), edit::Gesture::Double.open(Config::default().mode(&fixture_home())).map(str::to_string));
    }

    /// Recordings made with a real pen are committed next to the synthetic ones, named after the step they
    /// show: `<step key>.jsonl` or `<step key>-<anything>.jsonl`. Each must pass its step. None yet is fine.
    #[test]
    fn every_real_recording_passes_the_step_it_is_named_after() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/live");
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let mut checked = 0;
        for name in names.iter().filter(|n| n.ends_with(".jsonl") && !n.starts_with("synthetic-") && !n.starts_with("panel-")) {
            let stem = name.trim_end_matches(".jsonl");
            // The longest step key the name starts with: "side-double-back-2" is SideDoubleBack, not SideDouble.
            let step = Step::ALL
                .into_iter()
                .filter(|s| stem == s.key() || stem.starts_with(&format!("{}-", s.key())))
                .max_by_key(|s| s.key().len())
                .unwrap_or_else(|| panic!("{name} is not named after a step ({})", Step::ALL.map(Step::key).join(", ")));
            let lines = recording(name);
            assert!(lines.len() >= 2, "{name} has fewer than two lines");
            assert!(passed_by(&lines).contains(&step), "{name} does not pass {step:?}; it passes {:?}", passed_by(&lines));
            checked += 1;
        }
        println!("{checked} real recordings checked");
    }

    /// Play a recording into a session on a simulated clock, 10 ms at a time, as the page would.
    fn play(session: &mut Session, lines: &[PenLive], skip: &[Step]) {
        session.set_home(Some(&fixture_home()));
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
        assert_eq!(lines[0].mode, lines.last().unwrap().mode, "the run ends in the mode it began in");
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
    fn without_the_default_modes_name_the_steps_of_the_other_mode_wait() {
        let lines = recording("synthetic-full-run.jsonl");
        let mut s = Session::new();
        play(&mut s, &lines, &[]);
        // `play` tells the session; a session that was never told stops at the first such step.
        let mut untold = Session::new();
        let t0 = lines[0].t_ms;
        for (i, l) in lines.iter().enumerate() {
            untold.observe(&lines[i..=i], l.t_ms - t0);
        }
        untold.observe(&[], lines.last().unwrap().t_ms - t0 + 5000);
        assert_eq!(untold.current(), Some(Step::Pan));
        assert_eq!(s.phase(), Phase::Summary);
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
        let i = Step::ALL.iter().position(|x| *x == Step::TopDouble).unwrap();
        let mut s = Session::new();
        s.observe(&[top(1000, 7, Top::Hold)], 0);
        s.jump(i, 10);
        s.interrupt(20);
        s.observe(&[at(50, |_| {})], 100);
        assert_eq!(s.phase(), Phase::Waiting(i), "the first line after a break is the baseline");
        s.observe(&[top(400, 1, Top::Double)], 500);
        assert!(matches!(s.phase(), Phase::Ticked { step, .. } if step == i), "1 is new although the old count was 7");
        assert_eq!(s.results()[i], Some(Outcome::Passed));
        // A break while the tick is up does not undo it.
        s.interrupt(600);
        assert!(matches!(s.phase(), Phase::Ticked { step, .. } if step == i));
        assert_eq!(s.results()[i], Some(Outcome::Passed));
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
