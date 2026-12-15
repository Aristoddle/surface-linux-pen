use crate::config::*;
use crate::engine::*;

// IPTS stylus on the Surface Laptop 1 reports roughly 10 units per 0.1 mm; any fixed value works for the logic.
const G: Geometry = Geometry { x_units_per_mm: 10.0, y_units_per_mm: 10.0 };

/// The first mapping (side+drag scrolls by default, no side double-click): the older tests exercise it.
const SCROLL_FIRST: &str = r#"
version = 1
default_mode = "ink"
[modes.ink]
side_drag = "scroll"
top_double = { goto = "zoom" }
[modes.zoom]
side_drag = "zoom"
top_double = { goto = "ink" }
timeout_s = 30
"#;

/// The side-double-click mapping (Click <-> Scroll, top double = Zoom with eraser zoom): kept as a supported config.
const SIDE_DOUBLE: &str = r#"
version = 1
default_mode = "click"
[modes.click]
side_drag = "passthrough"
side_double = { goto = "scroll" }
top_double = { goto = "zoom" }
[modes.scroll]
side_drag = "scroll"
side_double = { goto = "click" }
top_double = { goto = "zoom" }
[modes.zoom]
side_drag = "zoom"
eraser_drag = "zoom"
side_double = { goto = "click" }
top_double = { goto = "click" }
timeout_s = 30
"#;

fn eng_sd() -> Engine {
    Engine::new(Config::parse(SIDE_DOUBLE).unwrap(), G, 0)
}

fn eng() -> Engine {
    Engine::new(Config::parse(SCROLL_FIRST).unwrap(), G, 0)
}

fn frame(e: &mut Engine, evs: &[(u16, u16, i32)], t: u64) -> Vec<Out> {
    let mut out = vec![];
    for &(k, c, v) in evs {
        out.extend(e.on_stylus(Raw::new(k, c, v), t));
    }
    out.extend(e.on_stylus(Raw::syn(), t));
    out
}

fn stylus_keys(out: &[Out]) -> Vec<(u16, i32)> {
    out.iter()
        .filter_map(|o| if let Out::Stylus(f) = o { Some(f) } else { None })
        .flatten()
        .filter(|r| r.kind == EV_KEY)
        .map(|r| (r.code, r.value))
        .collect()
}

fn wheel_sum(out: &[Out]) -> (i32, i32, bool) {
    out.iter().fold((0, 0, false), |(v, h, c), o| match o {
        Out::Wheel { v: dv, h: dh, ctrl } => (v + dv, h + dh, c || *ctrl),
        _ => (v, h, c),
    })
}

fn hover(e: &mut Engine, x: i32, y: i32) {
    frame(e, &[(EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, x), (EV_ABS, ABS_Y, y)], 1);
}

#[test]
fn default_config_is_joes_mapping() {
    let c = Config::default();
    assert_eq!(c.default_mode, "click");
    assert_eq!(c.modes["click"].side_drag, DragAction::Passthrough);
    assert_eq!(c.modes["click"].side_double, Some(Trigger { goto: Some("nav".into()), ..Default::default() }));
    assert_eq!(c.modes["click"].top_double, Some(Trigger { open: Some("panel".into()), ..Default::default() }));
    assert_eq!(c.modes["nav"].tip_drag, DragAction::Scroll);
    assert_eq!(c.modes["nav"].side_drag, DragAction::Zoom);
    assert_eq!(c.modes["nav"].eraser_drag, DragAction::Zoom);
    assert_eq!(c.modes["nav"].timeout_s, None, "a full mode switch stays until you leave it");
    // round-trips through TOML unchanged (the app writes what facetd reads)
    assert_eq!(Config::parse(&c.to_toml()).unwrap(), c);
}

#[test]
fn config_rejects_unknown_goto_and_unknown_keys() {
    let bad = DEFAULT_TOML.replace("side_double = { goto = \"nav\" }", "side_double = { goto = \"nva\" }");
    assert!(matches!(Config::parse(&bad), Err(ConfigError::UnknownGoto { .. })));
    let typo = DEFAULT_TOML.replace("side_drag = \"zoom\"", "side_drga = \"zoom\"");
    assert_ne!(typo, DEFAULT_TOML);
    assert_ne!(bad, DEFAULT_TOML);
    assert!(matches!(Config::parse(&typo), Err(ConfigError::Toml(_))));
}

#[test]
fn plain_ink_passes_through_untouched() {
    let mut e = eng();
    hover(&mut e, 100, 100);
    let out = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1), (EV_ABS, 24, 900)], 2);
    assert_eq!(stylus_keys(&out), vec![(BTN_TOUCH, 1)]);
    let out = frame(&mut e, &[(EV_ABS, ABS_Y, 400)], 3);
    assert_eq!(out.len(), 1, "motion passes through");
    assert_eq!(wheel_sum(&out), (0, 0, false));
}

#[test]
fn side_drag_scrolls_and_never_clicks() {
    let mut e = eng();
    hover(&mut e, 100, 100);
    let out = frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 2);
    assert!(stylus_keys(&out).is_empty(), "side press is withheld in a drag mode");
    assert!(frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 3).is_empty(), "tip-down held back");
    // drag 20 mm down = 5 detents of natural scroll (content follows the pen: wheel up)
    let mut all = vec![];
    for i in 1..=20 {
        all.extend(frame(&mut e, &[(EV_ABS, ABS_Y, 100 + i * 10)], 3 + i as u64));
    }
    let aims: Vec<_> = all.iter().filter_map(|o| if let Out::PointerTo { x, y } = o { Some((*x, *y)) } else { None }).collect();
    assert_eq!(aims, vec![(100, 100)], "pointer aimed once, at the touch point, before any wheel");
    let first_wheel = all.iter().position(|o| matches!(o, Out::Wheel { .. })).unwrap();
    let aim_at = all.iter().position(|o| matches!(o, Out::PointerTo { .. })).unwrap();
    assert!(aim_at < first_wheel, "aim precedes the first wheel step");
    let (v, h, ctrl) = wheel_sum(&all);
    assert!((v - 600).abs() <= 120, "~5 detents, got {v}");
    assert_eq!((h, ctrl), (0, false));
    assert!(stylus_keys(&all).is_empty(), "the desktop sees no ink during the drag");
    let up = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 30);
    assert!(stylus_keys(&up).is_empty(), "no tap replay after a real drag");
    let rel = frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 31);
    assert!(stylus_keys(&rel).is_empty(), "side release after a drag is swallowed, not a right click");
}

#[test]
fn side_tap_without_movement_is_still_a_right_click() {
    let mut e = eng();
    hover(&mut e, 100, 100);
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 2);
    frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 3);
    frame(&mut e, &[(EV_ABS, ABS_X, 103)], 4); // 0.3 mm: under the 1.5 mm threshold
    let up = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 5);
    assert_eq!(stylus_keys(&up), vec![(BTN_STYLUS, 1), (BTN_TOUCH, 1), (BTN_TOUCH, 0)]);
    let rel = frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 6);
    assert_eq!(stylus_keys(&rel), vec![(BTN_STYLUS, 0)], "exactly one release, no second click");
}

#[test]
fn side_click_in_hover_is_delivered_on_release() {
    let mut e = eng();
    hover(&mut e, 100, 100);
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 2);
    let rel = frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 3);
    assert_eq!(stylus_keys(&rel), vec![(BTN_STYLUS, 1), (BTN_STYLUS, 0)]);
}

#[test]
fn double_click_enters_zoom_where_drag_up_zooms_in_and_double_again_exits() {
    let mut e = eng();
    let out = e.on_top(Top::Double, 1);
    assert!(matches!(&out[..], [Out::ModeChanged { to, .. }] if to == "zoom"));
    hover(&mut e, 100, 500);
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 2);
    frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 3);
    let mut all = vec![];
    for i in 1..=16 {
        all.extend(frame(&mut e, &[(EV_ABS, ABS_Y, 500 - i * 10)], 3 + i as u64)); // 16 mm up
    }
    let (v, _, ctrl) = wheel_sum(&all);
    assert!(ctrl, "zoom is Ctrl+wheel");
    assert!((v - 240).abs() <= 120, "16 mm / 8 mm = ~2 detents in, got {v}");
    let out = e.on_top(Top::Double, 30);
    assert!(matches!(&out[..], [Out::ModeChanged { to, .. }] if to == "ink"));
}

#[test]
fn hold_always_returns_home_and_idle_timeout_too() {
    let mut e = eng();
    e.on_top(Top::Double, 0);
    assert_eq!(e.mode(), "zoom");
    e.on_top(Top::Hold, 1);
    assert_eq!(e.mode(), "ink", "hold is the escape hatch");
    e.on_top(Top::Double, 2);
    assert!(e.tick(29_000).is_empty());
    let out = e.tick(30_002);
    assert!(matches!(&out[..], [Out::ModeChanged { reason: "timeout", .. }]));
    assert_eq!(e.mode(), "ink");
}

#[test]
fn eraser_is_never_hijacked() {
    let mut e = eng();
    frame(&mut e, &[(EV_KEY, BTN_TOOL_RUBBER, 1), (EV_ABS, ABS_X, 1), (EV_ABS, ABS_Y, 1)], 1);
    let out = frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1), (EV_KEY, BTN_TOUCH, 1)], 2);
    assert_eq!(stylus_keys(&out), vec![(BTN_STYLUS, 1), (BTN_TOUCH, 1)]);
}

// ---- tool settling (measured flicker: pen/eraser bit flips ~45 ms apart in hover)

fn tool_keys(out: &[Out]) -> Vec<(u16, i32)> {
    stylus_keys(out).into_iter().filter(|(c, _)| *c == BTN_TOOL_PEN || *c == BTN_TOOL_RUBBER).collect()
}

#[test]
fn hover_tool_flicker_never_reaches_the_desktop() {
    let mut e = eng();
    let mut all = frame(&mut e, &[(EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, 100), (EV_ABS, ABS_Y, 100)], 0);
    for i in 0..10u64 {
        let (pen, rub) = if i % 2 == 0 { (0, 1) } else { (1, 0) };
        all.extend(frame(&mut e, &[(EV_KEY, BTN_TOOL_PEN, pen), (EV_KEY, BTN_TOOL_RUBBER, rub)], 10 + i * 45));
        all.extend(e.tick(10 + i * 45 + 20));
    }
    assert_eq!(tool_keys(&all), vec![(BTN_TOOL_PEN, 1)], "one proximity-in, no flicker");
    assert!(!e.pen().rubber);
}

#[test]
fn a_real_flip_to_the_eraser_settles_after_80ms_and_prox_out_after_120ms() {
    let mut e = eng();
    let mut all = frame(&mut e, &[(EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, 100), (EV_ABS, ABS_Y, 100)], 0);
    all.extend(frame(&mut e, &[(EV_KEY, BTN_TOOL_PEN, 0), (EV_KEY, BTN_TOOL_RUBBER, 1)], 10));
    all.extend(e.tick(60));
    assert_eq!(tool_keys(&all), vec![(BTN_TOOL_PEN, 1)], "not yet");
    all.extend(e.tick(95));
    assert_eq!(tool_keys(&all), vec![(BTN_TOOL_PEN, 1), (BTN_TOOL_PEN, 0), (BTN_TOOL_RUBBER, 1)]);
    assert!(e.pen().rubber);
    let mut out = frame(&mut e, &[(EV_KEY, BTN_TOOL_RUBBER, 0)], 200);
    out.extend(e.tick(300));
    assert!(tool_keys(&out).is_empty(), "proximity-out held for 120 ms");
    out.extend(e.tick(325));
    assert_eq!(tool_keys(&out), vec![(BTN_TOOL_RUBBER, 0)]);
    assert!(!e.pen().in_range);
}

#[test]
fn the_tool_is_frozen_for_the_whole_contact_and_latched_at_touch() {
    let mut e = eng();
    frame(&mut e, &[(EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, 100), (EV_ABS, ABS_Y, 100)], 0);
    // flicker says "pen" but the eraser end lands: the contact is an eraser contact from its first frame
    let down = frame(&mut e, &[(EV_KEY, BTN_TOOL_PEN, 0), (EV_KEY, BTN_TOOL_RUBBER, 1), (EV_KEY, BTN_TOUCH, 1)], 5);
    assert_eq!(stylus_keys(&down), vec![(BTN_TOOL_PEN, 0), (BTN_TOOL_RUBBER, 1), (BTN_TOUCH, 1)]);
    let mut mid = vec![];
    for i in 0..6u64 {
        let (pen, rub) = if i % 2 == 0 { (1, 0) } else { (0, 1) };
        mid.extend(frame(&mut e, &[(EV_KEY, BTN_TOOL_PEN, pen), (EV_KEY, BTN_TOOL_RUBBER, rub), (EV_ABS, ABS_X, 110 + i as i32)], 50 + i * 100));
    }
    assert!(tool_keys(&mid).is_empty(), "no tool change while touching, however long the flicker lasts");
    assert!(e.pen().rubber);
}

// ---- side double-click (Joe 2026-12-14: double-click the side button to go in or out of click vs scroll)

fn side_click(e: &mut Engine, t: u64) -> Vec<Out> {
    let mut out = frame(e, &[(EV_KEY, BTN_STYLUS, 1)], t);
    out.extend(frame(e, &[(EV_KEY, BTN_STYLUS, 0)], t + 100));
    out
}

#[test]
fn side_double_click_in_hover_cycles_click_scroll_draw_and_clicks_nothing() {
    let mut e = eng_sd();
    assert_eq!(e.mode(), "click");
    hover(&mut e, 100, 100);
    let mut out = side_click(&mut e, 1000);
    out.extend(side_click(&mut e, 1300));
    assert!(matches!(out.iter().find(|o| matches!(o, Out::ModeChanged { .. })), Some(Out::ModeChanged { to, reason: "side_double", .. }) if to == "scroll"));
    out.extend(e.tick(3000));
    assert!(stylus_keys(&out).iter().all(|(c, _)| *c != BTN_STYLUS), "the two clicks are swallowed, no context menu");
    let mut back = side_click(&mut e, 5000);
    back.extend(side_click(&mut e, 5250));
    assert_eq!(e.mode(), "click");
    assert!(stylus_keys(&back).iter().all(|(c, _)| *c != BTN_STYLUS));
}

#[test]
fn a_single_hover_click_is_delivered_once_the_double_click_window_closes() {
    let mut e = eng_sd();
    hover(&mut e, 100, 100);
    let out = side_click(&mut e, 1000);
    assert!(stylus_keys(&out).is_empty(), "held back while a second click could still come");
    assert!(e.wants_fast_tick());
    assert!(e.tick(1300).is_empty());
    assert_eq!(stylus_keys(&e.tick(1520)), vec![(BTN_STYLUS, 1), (BTN_STYLUS, 0)]);
    assert_eq!(e.mode(), "click");
}

#[test]
fn click_mode_side_plus_contact_is_a_plain_right_click_with_no_delay() {
    let mut e = eng_sd();
    hover(&mut e, 100, 100);
    assert!(stylus_keys(&frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 1000)).is_empty());
    let down = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 1200);
    assert_eq!(stylus_keys(&down), vec![(BTN_STYLUS, 1), (BTN_TOUCH, 1)]);
    let mv = frame(&mut e, &[(EV_ABS, ABS_Y, 400)], 1250);
    assert_eq!(wheel_sum(&mv), (0, 0, false), "click mode never scrolls");
    frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 1300);
    assert_eq!(stylus_keys(&frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 1350)), vec![(BTN_STYLUS, 0)]);
}

#[test]
fn slow_side_presses_are_two_clicks_not_a_double() {
    let mut e = eng_sd();
    hover(&mut e, 100, 100);
    let mut out = frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 1000);
    out.extend(frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 1800)); // 800 ms press: a deliberate click
    assert_eq!(stylus_keys(&out), vec![(BTN_STYLUS, 1), (BTN_STYLUS, 0)]);
    assert_eq!(e.mode(), "click");
}

// ---- eraser zoom (Joe 2026-12-14: push the eraser up or right to zoom big, down or left to zoom small)

#[test]
fn eraser_drag_zooms_on_both_axes_and_never_erases() {
    let mut e = eng_sd();
    e.on_top(Top::Double, 0);
    assert_eq!(e.mode(), "zoom");
    let mut all = frame(&mut e, &[(EV_KEY, BTN_TOOL_RUBBER, 1), (EV_ABS, ABS_X, 4000), (EV_ABS, ABS_Y, 4000)], 0);
    all.extend(frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_PRESSURE, 900)], 10));
    let up = frame(&mut e, &[(EV_ABS, ABS_Y, 4000 - (16.0 * G.y_units_per_mm) as i32)], 30);
    let (v, _, ctrl) = wheel_sum(&up);
    assert!(ctrl && v > 200 && v <= 240, "16 mm up = 2 zoom-in steps, got {v}");
    assert!(matches!(up[0], Out::PointerTo { x: 4000, y: 4000 }), "aimed where the eraser landed");
    let right = frame(&mut e, &[(EV_ABS, ABS_X, 4000 + (8.0 * G.x_units_per_mm) as i32)], 50);
    assert!(wheel_sum(&right).0 > 100, "right also zooms in");
    let down = frame(&mut e, &[(EV_ABS, ABS_Y, 4000 + (16.0 * G.y_units_per_mm) as i32)], 70);
    assert!(wheel_sum(&down).0 < -400, "down zooms out");
    all.extend(up);
    all.extend(right);
    all.extend(down);
    all.extend(frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 90));
    assert!(stylus_keys(&all).iter().all(|(c, _)| *c != BTN_TOUCH), "the desktop never sees an eraser contact");
}

#[test]
fn outside_zoom_mode_the_eraser_erases() {
    let mut e = eng_sd();
    frame(&mut e, &[(EV_KEY, BTN_TOOL_RUBBER, 1), (EV_ABS, ABS_X, 100), (EV_ABS, ABS_Y, 100)], 0);
    let down = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 3200);
    assert!(stylus_keys(&down).contains(&(BTN_TOUCH, 1)));
    let mv = frame(&mut e, &[(EV_ABS, ABS_Y, 900)], 3250);
    assert_eq!(wheel_sum(&mv), (0, 0, false));
}

// ---- tip feel (measured: lightest contact 0.16 of range, firm press 0.82)

#[test]
fn pressure_curve_stretches_the_usable_range_to_the_full_range() {
    let t = Config::default().tuning;
    assert_eq!(t.map_pressure(656, 4096), 1, "the lightest real contact is the bottom of the range, never zero");
    assert_eq!(t.map_pressure(3277, 4096), 4096, "0.80 of raw is full pressure");
    let mid = t.map_pressure(1966, 4096);
    assert!((2040..=2056).contains(&mid), "halfway between floor and ceiling is half pressure, got {mid}");
    let mut e = Engine::new(Config::default(), G, 0);
    hover(&mut e, 100, 100);
    let out = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_PRESSURE, 1966)], 10);
    let seen: Vec<i32> = out
        .iter()
        .flat_map(|o| match o {
            Out::Stylus(f) => f.iter().filter(|r| r.kind == EV_ABS && r.code == ABS_PRESSURE).map(|r| r.value).collect(),
            _ => vec![],
        })
        .collect();
    assert_eq!(seen, vec![mid]);
    assert_eq!(e.pen().pressure, mid);
}

// ---- Nav: one full mode switch (Joe 2026-12-14: "think about how photoshop does this")


fn nav() -> Engine {
    let mut e = Engine::new(Config::default(), G, 0);
    hover(&mut e, 100, 100);
    let mut out = side_click(&mut e, 10);
    out.extend(side_click(&mut e, 260));
    assert_eq!(e.mode(), "nav");
    assert!(stylus_keys(&out).iter().all(|(c, _)| *c != BTN_STYLUS), "entering Nav clicks nothing");
    e
}

#[test]
fn nav_tip_drag_pans_and_the_desktop_never_sees_the_contact() {
    let mut e = nav();
    hover(&mut e, 4000, 4000);
    let mut all = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_PRESSURE, 900)], 10);
    let mv = frame(&mut e, &[(EV_ABS, ABS_Y, 4000 + (20.0 * G.y_units_per_mm) as i32)], 30);
    let (v, _, ctrl) = wheel_sum(&mv);
    assert!(!ctrl && v > 560 && v <= 600, "20 mm down = 5 detents, content follows the pen; got {v}");
    all.extend(mv);
    let lift = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0), (EV_ABS, ABS_PRESSURE, 0)], 50);
    assert!(lift.contains(&Out::DragEnd), "the drag's end is announced so a held Ctrl can be released");
    all.extend(lift);
    assert!(stylus_keys(&all).iter().all(|(c, _)| *c != BTN_TOUCH), "no click, no ink");
}

#[test]
fn nav_never_clicks_tap_side_tap_and_hover_side_click_are_all_swallowed() {
    let mut e = nav();
    hover(&mut e, 100, 100);
    let mut all = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 10);
    all.extend(frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 60)); // plain tap
    all.extend(frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 200));
    all.extend(frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 300)); // hover side click
    all.extend(frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 500));
    all.extend(frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 550));
    all.extend(frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 600)); // side + tap
    all.extend(frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 650));
    all.extend(e.tick(2000));
    assert!(stylus_keys(&all).iter().all(|(c, _)| *c != BTN_TOUCH && *c != BTN_STYLUS), "got {:?}", stylus_keys(&all));
    assert_eq!(wheel_sum(&all), (0, 0, false));
}

#[test]
fn nav_side_swipe_zooms_and_side_double_or_top_hold_returns_to_click() {
    let mut e = nav();
    hover(&mut e, 4000, 4000);
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 1010);
    frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 1020);
    let up = frame(&mut e, &[(EV_ABS, ABS_Y, 4000 - (16.0 * G.y_units_per_mm) as i32)], 1040);
    let (v, _, ctrl) = wheel_sum(&up);
    assert!(ctrl && v > 200, "side + swipe up zooms in, got {v}");
    frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 1060);
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 1070);
    let mut out = side_click(&mut e, 3000);
    out.extend(side_click(&mut e, 3250));
    assert_eq!(e.mode(), "click", "no pen flip needed to get back");
    assert!(stylus_keys(&out).iter().all(|(c, _)| *c != BTN_STYLUS));
    side_click(&mut e, 5000);
    side_click(&mut e, 5250);
    assert_eq!(e.mode(), "nav");
    assert_eq!(
        e.on_top(Top::Double, 7000),
        vec![Out::Session { open: Some("panel".into()), run: None }],
        "top double asks the session to open the panel; the mode does not change"
    );
    assert_eq!(e.mode(), "nav");
}

#[test]
fn nav_pressing_side_mid_drag_turns_the_pan_into_a_zoom_and_back() {
    let mut e = nav();
    hover(&mut e, 4000, 4000);
    frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 1010);
    let step = (8.0 * G.y_units_per_mm) as i32;
    let pan = frame(&mut e, &[(EV_ABS, ABS_Y, 4000 + step)], 1020);
    let (v, _, ctrl) = wheel_sum(&pan);
    assert!(!ctrl && v > 0, "starts as a pan");
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 1030);
    let zoom = frame(&mut e, &[(EV_ABS, ABS_Y, 4000)], 1040);
    let (v, _, ctrl) = wheel_sum(&zoom);
    assert!(ctrl && v > 100, "side pressed mid-drag: swiping up now zooms in, got {v} ctrl={ctrl}");
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 0)], 1050);
    let pan2 = frame(&mut e, &[(EV_ABS, ABS_Y, 4000 + step)], 1060);
    let (v, _, ctrl) = wheel_sum(&pan2);
    assert!(!ctrl && v > 0, "side released: a pan again");
    let lift = frame(&mut e, &[(EV_KEY, BTN_TOUCH, 0)], 1070);
    assert!(lift.contains(&Out::DragEnd));
    let mut all = pan;
    all.extend(zoom);
    all.extend(pan2);
    all.extend(lift);
    all.extend(e.tick(3000));
    assert!(stylus_keys(&all).iter().all(|(c, _)| *c != BTN_TOUCH && *c != BTN_STYLUS), "still nothing clicked");
}

#[test]
fn click_mode_single_hover_side_click_is_a_right_click_after_the_double_click_window() {
    let mut e = Engine::new(Config::default(), G, 0);
    hover(&mut e, 100, 100);
    assert!(stylus_keys(&side_click(&mut e, 1000)).is_empty());
    assert_eq!(stylus_keys(&e.tick(1520)), vec![(BTN_STYLUS, 1), (BTN_STYLUS, 0)]);
    // side + touching the screen is never delayed
    frame(&mut e, &[(EV_KEY, BTN_STYLUS, 1)], 3000);
    assert_eq!(stylus_keys(&frame(&mut e, &[(EV_KEY, BTN_TOUCH, 1)], 3100)), vec![(BTN_STYLUS, 1), (BTN_TOUCH, 1)]);
}

// ---- user bindings (Joe 2026-12-14: "allow users to map their own actions/macros/commands/keys")

const BINDINGS: &str = r#"
version = 1
default_mode = "click"
[modes.click]
side_double = { goto = "nav", keys = "ctrl+shift+s" }
top_single = { run = "notify-send hello" }
top_hold = { keys = "Print" }
[modes.nav]
tip_drag = "scroll"
side_double = { goto = "click" }
"#;

#[test]
fn a_gesture_can_press_keys_run_a_command_and_switch_mode() {
    let mut e = Engine::new(Config::parse(BINDINGS).unwrap(), G, 0);
    assert_eq!(e.on_top(Top::Hold, 10), vec![Out::Chord(vec![99])], "Print");
    assert_eq!(e.on_top(Top::Single, 20), vec![Out::Session { open: None, run: Some("notify-send hello".into()) }]);
    hover(&mut e, 100, 100);
    side_click(&mut e, 1000);
    let out = side_click(&mut e, 1250);
    assert_eq!(out[0], Out::Chord(vec![29, 42, 31]), "ctrl+shift+s, in press order");
    assert_eq!(e.mode(), "nav");
    // In a mode where HOLD is unbound it is still the way home.
    e.on_top(Top::Hold, 3000);
    assert_eq!(e.mode(), "click");
}

#[test]
fn key_names_parse_and_bad_ones_are_rejected_with_the_offending_part() {
    use crate::keys::parse_chord;
    assert_eq!(parse_chord("Ctrl+Alt+Delete").unwrap(), vec![29, 56, 111]);
    assert_eq!(parse_chord("super+F5").unwrap(), vec![125, 63]);
    assert_eq!(parse_chord("F20").unwrap(), vec![190]);
    assert_eq!(parse_chord("ctrl+nope"), Err("nope".to_string()));
    let bad = BINDINGS.replace("\"Print\"", "\"Prnt\"");
    assert!(matches!(Config::parse(&bad), Err(ConfigError::BadKeys { part, .. }) if part == "Prnt"));
}

#[test]
fn releasing_side_mid_zoom_ends_the_zoom_at_once_so_ctrl_is_not_left_held() {
    let mut e = Engine::new(Config::default(), G, 0);
    e.on_top(Top::Hold, 0); // no-op in click; keeps the clock moving
    hover(&mut e, 4800, 3000);
    side_click(&mut e, 1000);
    side_click(&mut e, 1250);
    assert_eq!(e.mode(), "nav");
    let mut t = 3000;
    let mut feed = |e: &mut Engine, evs: &[(u16, u16, i32)]| {
        t += 10;
        let mut out = vec![];
        for (k, c, v) in evs.iter().chain(&[(0u16, 0u16, 0i32)]) {
            out.extend(e.on_stylus(Raw::new(*k, *c, *v), t));
        }
        out
    };
    feed(&mut e, &[(1, 331, 1)]);
    feed(&mut e, &[(1, 330, 1), (3, 24, 1500)]);
    let mut zoomed = false;
    for i in 1..=12 {
        zoomed |= feed(&mut e, &[(3, 1, 3000 - i * 38)]).iter().any(|o| matches!(o, Out::Wheel { ctrl: true, .. }));
    }
    assert!(zoomed, "side held from touch-down zooms");
    let out = feed(&mut e, &[(1, 331, 0)]);
    assert!(out.contains(&Out::DragEnd), "side released with the pen still: Ctrl goes up now, got {out:?}");
}

// ---- cases from the pre-release review: the daemon ticks after every event, so these tests tick too

/// One frame followed by a tick, as facetd does.
fn ft(e: &mut Engine, evs: &[(u16, u16, i32)], t: u64) -> Vec<Out> {
    let mut out = frame(e, evs, t);
    out.extend(e.tick(t));
    out
}

#[test]
fn a_slow_second_click_still_makes_a_double_even_when_the_clock_ticks_mid_press() {
    let mut e = Engine::new(Config::default(), G, 0);
    let mut out = ft(&mut e, &[(1, 320, 1), (3, 0, 4800), (3, 1, 3000)], 0);
    out.extend(ft(&mut e, &[(1, 331, 1)], 1000));
    out.extend(ft(&mut e, &[(1, 331, 0)], 1100));
    out.extend(ft(&mut e, &[(1, 331, 1)], 1450)); // starts 350 ms after the first release: inside the window
    out.extend(e.tick(1510)); // ...but the window closes while it is still held
    out.extend(ft(&mut e, &[(1, 331, 0)], 1550));
    out.extend(e.tick(2100));
    assert_eq!(e.mode(), "nav");
    assert!(stylus_keys(&out).iter().all(|(c, _)| *c != 331), "no click reaches the desktop: {out:?}");
}

#[test]
fn a_hover_click_is_not_lost_when_the_pen_is_pulled_away_at_once() {
    let mut e = Engine::new(Config::default(), G, 0);
    ft(&mut e, &[(1, 320, 1), (3, 0, 4800), (3, 1, 3000)], 0);
    let mut out = ft(&mut e, &[(1, 331, 1)], 1000);
    out.extend(ft(&mut e, &[(1, 331, 0)], 1080));
    out.extend(ft(&mut e, &[(1, 320, 0)], 1120));
    out.extend(e.tick(1260));
    out.extend(e.tick(1600));
    let keys = stylus_keys(&out);
    assert_eq!(keys.iter().filter(|k| **k == (331, 1)).count(), 1, "one right click: {keys:?}");
    let click_at = keys.iter().position(|k| *k == (331, 0)).unwrap();
    let out_at = keys.iter().position(|k| *k == (320, 0)).unwrap();
    assert!(click_at < out_at, "the click lands before the pen leaves: {keys:?}");
}

#[test]
fn nav_never_forwards_a_side_click_even_with_the_eraser_end_down() {
    let mut e = Engine::new(Config::default(), G, 0);
    ft(&mut e, &[(1, 320, 1), (3, 0, 4800), (3, 1, 3000)], 0);
    ft(&mut e, &[(1, 331, 1)], 1000);
    ft(&mut e, &[(1, 331, 0)], 1100);
    ft(&mut e, &[(1, 331, 1)], 1300);
    ft(&mut e, &[(1, 331, 0)], 1400);
    assert_eq!(e.mode(), "nav");
    ft(&mut e, &[(1, 320, 0), (1, 321, 1)], 3000);
    e.tick(3200); // the eraser is now the settled tool
    let mut out = ft(&mut e, &[(1, 331, 1)], 4000);
    out.extend(ft(&mut e, &[(1, 331, 0)], 4900)); // a long press, so not half of a double-click
    out.extend(e.tick(5500));
    assert!(stylus_keys(&out).iter().all(|(c, _)| *c != 331), "{out:?}");
}

#[test]
fn a_tool_change_that_matured_during_contact_is_delivered_after_the_tip_lifts() {
    let mut e = Engine::new(Config::default(), G, 0);
    ft(&mut e, &[(1, 320, 1), (3, 0, 4800), (3, 1, 3000)], 0);
    e.tick(200);
    ft(&mut e, &[(1, 320, 0), (1, 321, 1), (1, 330, 1), (3, 24, 1500)], 1005); // the eraser end lands
    ft(&mut e, &[(1, 321, 0), (1, 320, 1)], 1020); // flicker back to pen while touching
    let mut out = ft(&mut e, &[(1, 330, 0), (3, 24, 0)], 1120);
    out.extend(e.tick(1300));
    let keys = stylus_keys(&out);
    let up = keys.iter().position(|k| *k == (330, 0)).expect("tip-up reaches the desktop");
    let swap = keys.iter().position(|k| *k == (321, 0)).expect("then the eraser leaves");
    assert!(up < swap, "tip-up comes first: {keys:?}");
}

#[test]
fn losing_the_pen_mid_zoom_without_a_tip_up_ends_the_zoom() {
    let mut e = Engine::new(Config::default(), G, 0);
    ft(&mut e, &[(1, 320, 1), (3, 0, 4800), (3, 1, 3000)], 0);
    for (d, u) in [(1000, 1100), (1300, 1400)] {
        ft(&mut e, &[(1, 331, 1)], d);
        ft(&mut e, &[(1, 331, 0)], u);
    }
    assert_eq!(e.mode(), "nav");
    ft(&mut e, &[(1, 331, 1)], 3000);
    ft(&mut e, &[(1, 330, 1), (3, 24, 1500)], 3010);
    let mut zoomed = false;
    for i in 1..=12 {
        zoomed |= ft(&mut e, &[(3, 1, 3000 - i * 38)], 3010 + i as u64 * 10).iter().any(|o| matches!(o, Out::Wheel { ctrl: true, .. }));
    }
    assert!(zoomed);
    let mut out = ft(&mut e, &[(1, 320, 0)], 3200); // proximity lost, no BTN_TOUCH 0
    out.extend(e.tick(3260));
    assert!(!out.contains(&Out::DragEnd), "a short dropout is bridged");
    out.extend(e.tick(3400));
    assert!(out.contains(&Out::DragEnd), "a real loss ends the zoom, so Ctrl is released: {out:?}");
    assert!(!e.pen().touch && !e.pen().in_range);
}
