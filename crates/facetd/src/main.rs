//! facetd: the Facet pen service.
//!
//! Finds the Surface stylus ("IPTSD Virtual Stylus …") and the pen's BLE top button ("Surface Pen Keyboard") by
//! name, follows them across suspend/resume and BLE sleep, grabs them, runs facet-core's Engine, and re-emits:
//!   - "Facet Stylus": a uinput clone of the stylus (same axes, ranges, properties) carrying everything that is not a
//!     gesture, so ink, pressure, hover and the eraser behave exactly as before;
//!   - "Facet Pointer": a uinput wheel (hi-res + legacy) with Ctrl, for scroll and zoom.
//!
//! Safety: an evdev grab is released by the kernel when this process exits or crashes, so the desktop falls back to
//! the plain stylus on its own. `--observe` never grabs or emits: it logs what it would do.

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, Device, EventType, InputEvent, InputId, KeyCode, PropType,
    RelativeAxisCode,
    UinputAbsSetup,
};
use facet_core::{Config, DeviceStatus, Engine, Geometry, Out, PenLive, Raw, Status, Top};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const STYLUS_PREFIX: &str = "IPTSD Virtual Stylus";
const TOP_NAME: &str = "Surface Pen Keyboard";
const CLONE_NAME: &str = "Facet Stylus";
const POINTER_NAME: &str = "Facet Pointer";
const KEYS_NAME: &str = "Facet Keys";
const MAX_LIVE_CLIENTS: usize = 16;

enum Msg {
    StylusAttached { node: String, abs: Vec<(AbsoluteAxisCode, AbsInfo)>, keys: Vec<KeyCode>, props: Vec<PropType>, id: evdev::InputId },
    StylusEvent(Raw),
    StylusDetached,
    TopAttached(String),
    Top(Top),
    TopDetached,
}

/// Milliseconds since the service started, from the monotonic clock. All gesture timing uses this, so a
/// wall-clock step (NTP, resume) cannot stretch or shrink a double-click window.
fn mono_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Press or release the Ctrl that turns wheel steps into zoom. `down` follows the device: it only changes when
/// the event was actually sent, so a failed release is retried at the next opportunity.
fn set_ctrl(pointer: &mut Option<VirtualDevice>, down: &mut bool, want: bool) {
    if *down == want {
        return;
    }
    let Some(p) = pointer.as_mut() else {
        *down = false;
        return;
    };
    match p.emit(&[InputEvent::new(EventType::KEY.0, KeyCode::KEY_LEFTCTRL.0, want as i32)]) {
        Ok(()) => *down = want,
        Err(e) => log(format!("could not {} Ctrl: {e}", if want { "press" } else { "release" })),
    }
}

/// Wall-clock milliseconds, for timestamps people read (status.json, the live feed).
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn log(msg: impl AsRef<str>) {
    eprintln!("facetd: {}", msg.as_ref());
}

fn find(pred: impl Fn(&str) -> bool) -> Option<(PathBuf, Device)> {
    evdev::enumerate().find(|(_, d)| d.name().map(&pred).unwrap_or(false))
}

/// Follow the stylus forever: open, optionally grab, stream events, and re-find it after it disappears.
fn follow_stylus(tx: Sender<Msg>, grab: bool) {
    loop {
        let Some((path, mut dev)) = find(|n| n.starts_with(STYLUS_PREFIX)) else {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        };
        let abs: Vec<_> = match dev.get_absinfo() {
            Ok(it) => it.collect(),
            Err(e) => {
                log(format!("stylus absinfo failed: {e}"));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        let keys = dev.supported_keys().map(|k| k.iter().collect()).unwrap_or_default();
        let props = dev.properties().iter().collect();
        let id = dev.input_id();
        if grab {
            if let Err(e) = dev.grab() {
                log(format!("stylus grab failed ({e}); retrying"));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        let node = path.display().to_string();
        if tx.send(Msg::StylusAttached { node, abs, keys, props, id }).is_err() {
            return;
        }
        'read: loop {
            match dev.fetch_events() {
                Ok(evs) => {
                    for ev in evs {
                        let raw = Raw::new(ev.event_type().0, ev.code(), ev.value());
                        if tx.send(Msg::StylusEvent(raw)).is_err() {
                            return;
                        }
                    }
                }
                Err(e) => {
                    // ENODEV is the normal case: resume, or iptsd restarted.
                    if e.raw_os_error() != Some(19) {
                        log(format!("stylus read failed: {e}"));
                    }
                    break 'read;
                }
            }
        }
        let _ = tx.send(Msg::StylusDetached);
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Follow the pen's BLE keyboard (top button). It vanishes whenever the pen sleeps.
fn follow_top(tx: Sender<Msg>, grab: bool) {
    loop {
        let Some((path, mut dev)) = find(|n| n == TOP_NAME) else {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        if grab {
            if let Err(e) = dev.grab() {
                log(format!("top-button grab failed ({e}); retrying"));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        if tx.send(Msg::TopAttached(path.display().to_string())).is_err() {
            return;
        }
        'read: loop {
            match dev.fetch_events() {
                Ok(evs) => {
                    for ev in evs {
                        if ev.event_type() != EventType::KEY || ev.value() != 1 {
                            continue;
                        }
                        let g = match KeyCode::new(ev.code()) {
                            KeyCode::KEY_F20 => Top::Single,
                            KeyCode::KEY_F19 => Top::Double,
                            KeyCode::KEY_F18 => Top::Hold,
                            _ => continue, // KEY_LEFTMETA accompanies each chord
                        };
                        if tx.send(Msg::Top(g)).is_err() {
                            return;
                        }
                    }
                }
                Err(_) => break 'read, // BLE link went to sleep
            }
        }
        let _ = tx.send(Msg::TopDetached);
    }
}

/// `FACET_NAME_SUFFIX` (e.g. " (test)") renames the virtual devices so a test harness can have libinput ignore them.
fn vname(base: &str) -> String {
    format!("{base}{}", std::env::var("FACET_NAME_SUFFIX").unwrap_or_default())
}

fn build_clone(
    abs: &[(AbsoluteAxisCode, AbsInfo)],
    keys: &[KeyCode],
    props: &[PropType],
    src: Option<InputId>,
) -> std::io::Result<VirtualDevice> {
    let mut k = AttributeSet::<KeyCode>::new();
    keys.iter().for_each(|c| k.insert(*c));
    let mut p = AttributeSet::<PropType>::new();
    props.iter().for_each(|c| p.insert(*c));
    let name = vname(CLONE_NAME);
    let mut b = VirtualDevice::builder()?.name(&name).with_keys(&k)?.with_properties(&p)?;
    // Carry the real digitizer's vendor:product, so the desktop can describe the clone truthfully (libwacom entry
    // packaging/libwacom/). The bus is USB because libwacom cannot match iptsd's BUS_VIRTUAL. Without this the clone
    // had evdev's placeholder id 1234:5678 and GNOME called it an unknown tablet with a tilt pen and two buttons.
    if let Some(id) = src {
        b = b.input_id(InputId::new(BusType::BUS_USB, id.vendor(), id.product(), id.version()));
    }
    for (code, info) in abs {
        b = b.with_absolute_axis(&UinputAbsSetup::new(*code, *info))?;
    }
    b.build()
}

/// An ABSOLUTE pointer on the stylus's own coordinate grid (libinput: absolute pointer, like a VM tablet), so
/// facetd can put the desktop pointer exactly under the pen before wheeling. Plus wheel (hi-res + legacy) and Ctrl.
fn build_pointer(abs: &[(AbsoluteAxisCode, AbsInfo)]) -> std::io::Result<VirtualDevice> {
    let mut rel = AttributeSet::<RelativeAxisCode>::new();
    for r in [
        RelativeAxisCode::REL_WHEEL,
        RelativeAxisCode::REL_HWHEEL,
        RelativeAxisCode::REL_WHEEL_HI_RES,
        RelativeAxisCode::REL_HWHEEL_HI_RES,
    ] {
        rel.insert(r);
    }
    let mut keys = AttributeSet::<KeyCode>::new();
    for c in [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE, KeyCode::KEY_LEFTCTRL] {
        keys.insert(c);
    }
    let name = vname(POINTER_NAME);
    let mut b = VirtualDevice::builder()?.name(&name).with_relative_axes(&rel)?.with_keys(&keys)?;
    for (code, info) in abs {
        if *code == AbsoluteAxisCode::ABS_X || *code == AbsoluteAxisCode::ABS_Y {
            b = b.with_absolute_axis(&UinputAbsSetup::new(*code, *info))?;
        }
    }
    b.build()
}

/// A plain keyboard for user-bound chords (`keys = "ctrl+shift+s"`).
fn build_keyboard() -> std::io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    facet_core::keys::all_codes().into_iter().for_each(|c| keys.insert(KeyCode::new(c)));
    VirtualDevice::builder()?.name(&vname(KEYS_NAME)).with_keys(&keys)?.build()
}

struct Wheel {
    acc_v: i32,
    acc_h: i32,
}

impl Wheel {
    /// Hi-res always; a legacy detent each time 120 hi-res units accumulate (what libinput expects).
    fn events(&mut self, v: i32, h: i32) -> Vec<InputEvent> {
        let rel = EventType::RELATIVE.0;
        let mut out = vec![];
        if v != 0 {
            out.push(InputEvent::new(rel, RelativeAxisCode::REL_WHEEL_HI_RES.0, v));
            self.acc_v += v;
            let d = self.acc_v / 120;
            if d != 0 {
                out.push(InputEvent::new(rel, RelativeAxisCode::REL_WHEEL.0, d));
                self.acc_v -= d * 120;
            }
        }
        if h != 0 {
            out.push(InputEvent::new(rel, RelativeAxisCode::REL_HWHEEL_HI_RES.0, h));
            self.acc_h += h;
            let d = self.acc_h / 120;
            if d != 0 {
                out.push(InputEvent::new(rel, RelativeAxisCode::REL_HWHEEL.0, d));
                self.acc_h -= d * 120;
            }
        }
        out
    }
}

fn geometry(abs: &[(AbsoluteAxisCode, AbsInfo)]) -> Geometry {
    let res = |code: AbsoluteAxisCode, fallback: f64| {
        abs.iter()
            .find(|(c, _)| *c == code)
            .map(|(_, i)| i.resolution())
            .filter(|r| *r > 0)
            .map(|r| r as f64)
            .unwrap_or(fallback)
    };
    Geometry { x_units_per_mm: res(AbsoluteAxisCode::ABS_X, 34.0), y_units_per_mm: res(AbsoluteAxisCode::ABS_Y, 38.0) }
}

fn write_status(dir: &Path, s: &Status) {
    let tmp = dir.join(".status.json.tmp");
    let dst = dir.join("status.json");
    if std::fs::write(&tmp, s.to_json()).and_then(|_| std::fs::rename(&tmp, &dst)).is_err() {
        log(format!("cannot write {}", dst.display()));
    }
}

struct Args {
    config: PathBuf,
    status_dir: PathBuf,
    observe: bool,
}

/// NAME's home directory from /etc/passwd; `/home/NAME` when the account is not listed there.
fn home_of(user: &str) -> PathBuf {
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|p| {
            p.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() > 5 && f[0] == user).map(|f| PathBuf::from(f[5]))
        })
        .unwrap_or_else(|| PathBuf::from("/home").join(user))
}

fn args() -> Args {
    let mut a = Args {
        config: std::env::var_os("FACET_CONFIG").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("facet.toml")),
        status_dir: std::env::var_os("RUNTIME_DIRECTORY")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/run/facet")),
        observe: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--config" => a.config = it.next().map(PathBuf::from).expect("--config PATH"),
            "--user" => {
                let user = it.next().expect("--user NAME");
                a.config = home_of(&user).join(".config/facet/facet.toml");
            }
            "--status-dir" => a.status_dir = it.next().map(PathBuf::from).expect("--status-dir DIR"),
            "--observe" => a.observe = true,
            "--print-default-config" => {
                print!("{}", facet_core::config::DEFAULT_TOML.trim_start());
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!(
                    "facetd [--user NAME | --config PATH] [--status-dir DIR] [--observe] [--print-default-config]\n\
                     --user: use NAME's ~/.config/facet/facet.toml (what facetd@NAME.service passes).\n\
                     --observe: read the pen and log what facetd would do; no grab, no virtual devices.\n\
                     Env: FACET_CONFIG, RUNTIME_DIRECTORY. Stop the service to get the plain pen back."
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("facetd: unknown argument {other} (see --help)");
                std::process::exit(2);
            }
        }
    }
    a
}

struct ConfigFile {
    path: PathBuf,
    mtime: Option<SystemTime>,
    seen: bool,
}

impl ConfigFile {
    /// Some(result) when the file changed since the last look (or on the first look); None when unchanged.
    fn poll(&mut self) -> Option<Result<Config, String>> {
        let m = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if self.seen && m == self.mtime {
            return None;
        }
        self.seen = true;
        self.mtime = m;
        Some(match std::fs::read_to_string(&self.path) {
            Ok(t) => Config::parse(&t).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()), // no file: built-in default
            // Unreadable is not the same as absent: keep the mapping that works and say why.
            Err(e) => Err(format!("cannot read {}: {e}", self.path.display())),
        })
    }
}

fn main() {
    let a = args();
    let grab = !a.observe;
    let _ = std::fs::create_dir_all(&a.status_dir);
    let mut cfgfile = ConfigFile { path: a.config.clone(), mtime: None, seen: false };
    let mut config_error = None;
    let cfg = match cfgfile.poll() {
        Some(Ok(c)) => c,
        Some(Err(e)) => {
            log(format!("{e}; using built-in default"));
            config_error = Some(e);
            Config::default()
        }
        None => Config::default(),
    };
    let mut engine = Engine::new(cfg, Geometry { x_units_per_mm: 34.0, y_units_per_mm: 38.0 }, mono_ms());

    let (tx, rx): (Sender<Msg>, Receiver<Msg>) = mpsc::channel();
    {
        let tx = tx.clone();
        std::thread::spawn(move || follow_stylus(tx, grab));
    }
    std::thread::spawn(move || follow_top(tx, grab));

    // Live feed: clients connect to live.sock and read one PenLive JSON line per change.
    let clients: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(vec![]));
    let new_client = Arc::new(AtomicBool::new(false));
    {
        let path = a.status_dir.join(facet_core::live::LIVE_SOCKET);
        let _ = std::fs::remove_file(&path);
        match UnixListener::bind(&path) {
            Ok(l) => {
                // The feed carries pen position and any bound command line, so it is for the pen's user only:
                // the socket goes to whoever owns the config directory. If that cannot be worked out (no config
                // directory yet), it stays readable by root alone.
                let owner = a.config.parent().and_then(|d| std::fs::metadata(d).ok()).map(|m| m.uid());
                let mode = match owner.map(|uid| std::os::unix::fs::chown(&path, Some(uid), None)) {
                    Some(Ok(())) => 0o600,
                    Some(Err(e)) => {
                        log(format!("live feed: cannot hand the socket to uid {}: {e}; root only", owner.unwrap_or(0)));
                        0o600
                    }
                    None => {
                        log("live feed: no config directory to take the owner from; root only");
                        0o600
                    }
                };
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
                let (clients, new_client) = (clients.clone(), new_client.clone());
                std::thread::spawn(move || {
                    for s in l.incoming() {
                        let Ok(s) = s else {
                            std::thread::sleep(Duration::from_millis(200)); // e.g. out of file descriptors
                            continue;
                        };
                        // Never let a reader that stopped reading stall the pen: a full buffer drops the client.
                        let _ = s.set_nonblocking(true);
                        if let Ok(mut c) = clients.lock() {
                            if c.len() >= MAX_LIVE_CLIENTS {
                                c.remove(0);
                            }
                            c.push(s);
                        }
                        new_client.store(true, Ordering::Relaxed); // the main loop sends it the current state
                    }
                });
            }
            Err(e) => log(format!("live feed disabled: cannot bind {}: {e}", path.display())),
        }
    }
    let mut geom = Geometry { x_units_per_mm: 34.0, y_units_per_mm: 38.0 };
    let mut maxes = (9600f32, 7200f32, 4096f32);
    let mut top_seq = 0u64;
    let mut last_live = Instant::now();
    let mut last_keys = (false, false, false, false);

    let mut clone: Option<VirtualDevice> = None;
    let mut pointer: Option<VirtualDevice> = None;
    let mut wheel = Wheel { acc_v: 0, acc_h: 0 };
    let mut ctrl_down = false;
    let mut keyboard: Option<VirtualDevice> = if grab { build_keyboard().map_err(|e| log(format!("cannot create {KEYS_NAME}: {e}"))).ok() } else { None };
    let (mut session_seq, mut session_open, mut session_run) = (0u64, None::<String>, None::<String>);
    let mut status = Status {
        version: facet_core::status::STATUS_VERSION,
        facetd_version: env!("CARGO_PKG_VERSION").into(),
        mode: engine.mode().into(),
        mode_label: engine.config().mode(engine.mode()).label.clone().unwrap_or_else(|| engine.mode().into()),
        default_mode: engine.config().default_mode.clone(),
        config_path: a.config.display().to_string(),
        config_error,
        ..Default::default()
    };
    let mut last_status = Instant::now() - Duration::from_secs(60);
    let mut last_cfg_poll = Instant::now();
    let mut dirty = true;
    log(format!("started ({}), config {}", if grab { "grab" } else { "observe" }, a.config.display()));

    loop {
        // A pending hover click or tool change needs the clock: tick fast only while one is waiting.
        let msg = rx.recv_timeout(Duration::from_millis(if engine.wants_fast_tick() { 15 } else { 250 }));
        let t = mono_ms();
        let mut outs: Vec<Out> = vec![];
        let mut live_force = false;
        let mut frame_seen = false;
        match msg {
            Ok(Msg::StylusAttached { node, abs, keys, props, id }) => {
                // New device instance (first start, resume, iptsd restart): fresh engine state, same config.
                geom = geometry(&abs);
                engine = Engine::new(engine.config().clone(), geom, t);
                if let Some((_, i)) = abs.iter().find(|(c, _)| *c == AbsoluteAxisCode::ABS_PRESSURE) {
                    engine.set_pressure_max(i.maximum());
                }
                let max_of = |code: AbsoluteAxisCode, d: f32| {
                    abs.iter().find(|(c, _)| *c == code).map(|(_, i)| i.maximum() as f32).filter(|m| *m > 0.0).unwrap_or(d)
                };
                maxes = (
                    max_of(AbsoluteAxisCode::ABS_X, 9600.0),
                    max_of(AbsoluteAxisCode::ABS_Y, 7200.0),
                    max_of(AbsoluteAxisCode::ABS_PRESSURE, 4096.0),
                );
                live_force = true;
                if grab {
                    clone = match build_clone(&abs, &keys, &props, Some(id)) {
                        Ok(c) => Some(c),
                        Err(e) => {
                            // The stylus is already grabbed, so staying up would mean a dead pen. Exit instead:
                            // the grab ends with the process and the plain pen comes back; systemd retries.
                            log(format!("cannot create {CLONE_NAME}: {e}; exiting so the pen is not left grabbed"));
                            std::process::exit(1);
                        }
                    };
                    ctrl_down = false; // a new pointer device starts with nothing held
                    pointer = match build_pointer(&abs) {
                        Ok(p) => Some(p),
                        Err(e) => {
                            // Without it Nav swallows the pen and nothing pans or zooms: same policy as above.
                            log(format!("cannot create {POINTER_NAME}: {e}; exiting so the pen is not left grabbed"));
                            std::process::exit(1);
                        }
                    };
                }
                log(format!("stylus {node} attached{}", if grab { " and grabbed" } else { " (observe)" }));
                status.stylus = DeviceStatus { node: Some(node), grabbed: grab && clone.is_some() };
                status.mode = engine.mode().into();
                status.mode_label = engine.mode_label();
                dirty = true;
            }
            Ok(Msg::StylusDetached) => {
                log("stylus detached");
                set_ctrl(&mut pointer, &mut ctrl_down, false); // never leave Ctrl held if the pen vanishes mid-zoom
                // Forget the half-finished gesture and tell the feed the pen is gone.
                engine = Engine::new(engine.config().clone(), geom, t);
                status.mode = engine.mode().into();
                status.mode_label = engine.mode_label();
                live_force = true;
                clone = None;
                status.stylus = DeviceStatus::default();
                dirty = true;
            }
            Ok(Msg::StylusEvent(raw)) => {
                if raw.kind == 0 {
                    status.frames += 1;
                    frame_seen = true;
                }
                outs = engine.on_stylus(raw, t);
            }
            Ok(Msg::TopAttached(node)) => {
                log(format!("top button {node} attached"));
                status.top_button = DeviceStatus { node: Some(node), grabbed: grab };
                dirty = true;
                live_force = true;
            }
            Ok(Msg::TopDetached) => {
                status.top_button = DeviceStatus::default();
                dirty = true;
                live_force = true;
            }
            Ok(Msg::Top(g)) => {
                log(format!("{} in mode {}", g.name(), engine.mode()));
                status.last_top = Some(g.name().into());
                top_seq += 1;
                live_force = true;
                outs = engine.on_top(g, t);
                dirty = true;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        outs.extend(engine.tick(t));

        if last_cfg_poll.elapsed() >= Duration::from_secs(1) {
            last_cfg_poll = Instant::now();
            if let Some(r) = cfgfile.poll() {
                match r {
                    Ok(c) => {
                        log("config reloaded");
                        status.config_error = None;
                        status.default_mode = c.default_mode.clone();
                        outs.extend(engine.set_config(c));
                        status.mode_label = engine.mode_label();
                    }
                    Err(e) => {
                        log(format!("config rejected, keeping previous: {e}"));
                        status.config_error = Some(e);
                    }
                }
                dirty = true;
            }
        }

        for o in outs {
            match o {
                Out::Stylus(frame) => {
                    let evs: Vec<InputEvent> = frame
                        .iter()
                        .filter(|r| r.kind != 0) // VirtualDevice::emit appends SYN_REPORT itself
                        .map(|r| InputEvent::new(r.kind, r.code, r.value))
                        .collect();
                    if let (Some(c), false) = (clone.as_mut(), evs.is_empty()) {
                        let _ = c.emit(&evs);
                    }
                }
                Out::Wheel { v, h, ctrl } => {
                    status.wheel_steps += 1;
                    // Ctrl is held for the WHOLE zoom drag and released at DragEnd. Pressing and releasing it
                    // around each wheel step lost the modifier on most steps (measured 2026-12-14 in the Gym:
                    // 13 of 84 sampled zoom steps arrived with Ctrl, the rest panned).
                    set_ctrl(&mut pointer, &mut ctrl_down, ctrl);
                    match pointer.as_mut() {
                        Some(p) => {
                            if let Err(e) = p.emit(&wheel.events(v, h)) {
                                log(format!("wheel step not sent: {e}"));
                            }
                        }
                        None if !grab => log(format!("would wheel v={v} h={h} ctrl={ctrl}")),
                        None => {}
                    }
                }
                Out::Chord(codes) => {
                    let key = EventType::KEY.0;
                    // A zoom in progress holds Ctrl on the pointer device; the desktop would add it to this
                    // chord. Let go for the chord and take it back afterwards.
                    let zooming = ctrl_down;
                    set_ctrl(&mut pointer, &mut ctrl_down, false);
                    match keyboard.as_mut() {
                        Some(k) => {
                            let down: Vec<InputEvent> = codes.iter().map(|c| InputEvent::new(key, *c, 1)).collect();
                            let up: Vec<InputEvent> = codes.iter().rev().map(|c| InputEvent::new(key, *c, 0)).collect();
                            if let Err(e) = k.emit(&down).and_then(|_| k.emit(&up)) {
                                log(format!("chord not sent: {e}"));
                            }
                        }
                        None if grab => log("chord not sent: the virtual keyboard could not be created"),
                        None => log(format!("would press keys {codes:?}")),
                    }
                    set_ctrl(&mut pointer, &mut ctrl_down, zooming);
                }
                Out::Session { open, run } => {
                    session_seq += 1;
                    session_open = open;
                    session_run = run;
                    live_force = true;
                }
                Out::DragEnd => {
                    set_ctrl(&mut pointer, &mut ctrl_down, false);
                    wheel = Wheel { acc_v: 0, acc_h: 0 }; // a pan's leftover must not leak into the next zoom
                }
                Out::PointerTo { x, y } => {
                    if let Some(p) = pointer.as_mut() {
                        // Two frames, the first one unit off: GNOME drops the first absolute event a fresh pointer
                        // device sends (measured 2026-12-14: first jump never moved the cursor, the second landed
                        // exactly), and the kernel drops a frame identical to the previous one. The second frame
                        // is the real aim.
                        let a = EventType::ABSOLUTE.0;
                        let near = if x as f32 >= maxes.0 { x - 1 } else { x + 1 }; // stay on the grid at the right edge
                        for (ax, ay) in [(near, y), (x, y)] {
                            let _ = p.emit(&[
                                InputEvent::new(a, AbsoluteAxisCode::ABS_X.0, ax),
                                InputEvent::new(a, AbsoluteAxisCode::ABS_Y.0, ay),
                            ]);
                        }
                    } else if !grab {
                        log(format!("would aim pointer at {x},{y}"));
                    }
                }
                Out::ModeChanged { from, to, label, reason } => {
                    log(format!("mode {from} -> {to} ({reason})"));
                    status.mode = to;
                    status.mode_label = label;
                    dirty = true;
                    live_force = true;
                }
            }
        }

        let pv = engine.pen();
        let keys = (pv.in_range, pv.touch, pv.side, pv.rubber);
        if live_force || new_client.swap(false, Ordering::Relaxed) || keys != last_keys || (frame_seen && last_live.elapsed() >= Duration::from_millis(16)) {
            last_keys = keys;
            last_live = Instant::now();
            let line = PenLive {
                t_ms: now_ms(),
                in_range: pv.in_range,
                touching: pv.touch,
                eraser: pv.rubber,
                side: pv.side,
                pressure: (pv.pressure as f32 / maxes.2).clamp(0.0, 1.0),
                x: (pv.x as f32 / maxes.0).clamp(0.0, 1.0),
                y: (pv.y as f32 / maxes.1).clamp(0.0, 1.0),
                mode: engine.mode().to_string(),
                last_top: status.last_top.clone(),
                top_seq,
                top_connected: status.top_button.node.is_some(),
                session_seq,
                session_open: session_open.clone(),
                session_run: session_run.clone(),
            }
            .to_line();
            if let Ok(mut c) = clients.lock() {
                c.retain_mut(|s| s.write_all(line.as_bytes()).is_ok());
            }
        }

        if dirty || last_status.elapsed() >= Duration::from_secs(5) {
            status.written_ms = now_ms();
            write_status(&a.status_dir, &status);
            last_status = Instant::now();
            dirty = false;
        }
    }
}
