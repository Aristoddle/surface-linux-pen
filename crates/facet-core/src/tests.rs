use crate::config::*;
use crate::engine::*;

// IPTS stylus on the Surface Laptop 1 reports roughly 10 units per 0.1 mm; any fixed value works for the logic.
const G: Geometry = Geometry { x_units_per_mm: 10.0, y_units_per_mm: 10.0 };

fn eng() -> Engine {
    Engine::new(Config::default(), G, 0)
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
    assert_eq!(c.default_mode, "ink");
    assert_eq!(c.modes["ink"].side_drag, DragAction::Scroll);
    assert_eq!(c.modes["zoom"].side_drag, DragAction::Zoom);
    assert_eq!(c.modes["zoom"].timeout_s, Some(30));
    // round-trips through TOML unchanged (the app writes what facetd reads)
    assert_eq!(Config::parse(&c.to_toml()).unwrap(), c);
}

#[test]
fn config_rejects_unknown_goto_and_unknown_keys() {
    let bad = DEFAULT_TOML.replace("goto = \"zoom\"", "goto = \"zom\"");
    assert!(matches!(Config::parse(&bad), Err(ConfigError::UnknownGoto { .. })));
    let typo = DEFAULT_TOML.replace("side_drag = \"scroll\"", "side_drga = \"scroll\"");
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
