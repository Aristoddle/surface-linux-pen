//! Start, stop and restart the pen service through systemd, and say what state it is in.
//!
//! Everything here is plain data and functions: command lines are built as argument lists, `systemctl`
//! output is parsed from strings, and the state machine is driven by events. The only code that touches the
//! OS is `OsRunner`, and only `spawn` hands it to a thread. Tests use a fake runner; nothing in the test
//! suite or in a screenshot run starts `systemctl`.

use crate::service::{human_age, Service};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

pub const SYSTEMCTL: &str = "systemctl";
/// How often the worker asks systemd whether the unit is active.
pub const POLL_EVERY: Duration = Duration::from_secs(2);

/// What a finished command left behind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Output {
    /// None: killed by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// `is-active` answers at once; longer means systemd is stuck.
pub const POLL_TIMEOUT: Duration = Duration::from_secs(10);
/// Start, stop and restart may wait for the unit, or for a polkit dialog to be answered.
pub const VERB_TIMEOUT: Duration = Duration::from_secs(90);

/// Runs one command to completion, or gives up at `timeout`.
/// Err: the command could not be started, or did not finish in time (text for the user).
pub trait Runner: Send {
    fn run(&self, program: &str, args: &[String], timeout: Duration) -> Result<Output, String>;
}

/// The real thing. Never used for systemctl in tests or screenshot runs.
pub struct OsRunner;

impl Runner for OsRunner {
    fn run(&self, program: &str, args: &[String], timeout: Duration) -> Result<Output, String> {
        use std::process::{Command, Stdio};
        let mut child = Command::new(program)
            .args(args)
            // No terminal prompt can ever wait on us.
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not run {program}: {e}"))?;
        // These commands print a line or two, far below a pipe's buffer, so waiting before reading is safe.
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if std::time::Instant::now() >= deadline => {
                    // Kill and reap, so a stuck command does not block the worker for ever.
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{program} {} did not finish within {} s and was stopped.", args.join(" "), timeout.as_secs_f32()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(e) => return Err(format!("could not wait for {program}: {e}")),
            }
        }
        let out = child.wait_with_output().map_err(|e| format!("could not read the output of {program}: {e}"))?;
        Ok(Output {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// `facetd@<user>.service` (packaging/facetd@.service is a per-user template).
pub fn unit_name(user: &str) -> String {
    format!("facetd@{user}.service")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Start,
    Stop,
    Restart,
    /// Start at boot: `systemctl enable`. Changes unit files, so polkit asks for an admin password.
    Enable,
    /// Do not start at boot: `systemctl disable`.
    Disable,
}

impl Verb {
    pub fn word(self) -> &'static str {
        match self {
            Verb::Start => "start",
            Verb::Stop => "stop",
            Verb::Restart => "restart",
            Verb::Enable => "enable",
            Verb::Disable => "disable",
        }
    }

    /// Enable and Disable change what happens at boot, not whether the service runs now.
    pub fn is_boot(self) -> bool {
        matches!(self, Verb::Enable | Verb::Disable)
    }
}

/// `systemctl is-active <unit>`
pub fn is_active_args(unit: &str) -> Vec<String> {
    vec!["is-active".to_string(), unit.to_string()]
}

/// `systemctl is-enabled <unit>`
pub fn is_enabled_args(unit: &str) -> Vec<String> {
    vec!["is-enabled".to_string(), unit.to_string()]
}

/// What `systemctl is-enabled` answered: Some(true) starts at boot, Some(false) does not, None unknown or neither
/// (static, masked, not installed).
pub fn parse_is_enabled(out: &Output) -> Option<bool> {
    match out.stdout.trim() {
        "enabled" | "enabled-runtime" => Some(true),
        "disabled" => Some(false),
        _ => None,
    }
}

/// `systemctl start|stop|restart|enable|disable <unit>`
pub fn verb_args(verb: Verb, unit: &str) -> Vec<String> {
    vec![verb.word().to_string(), unit.to_string()]
}

/// The command as the user would type it, for messages.
pub fn command_line(args: &[String]) -> String {
    format!("{SYSTEMCTL} {}", args.join(" "))
}

/// What `systemctl is-active` answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Active {
    Active,
    Activating,
    Deactivating,
    Inactive,
    Failed,
    /// Anything else, with the text to show (the unexpected word, or stderr when stdout was empty).
    Other(String),
}

/// `is-active` prints one word and exits non-zero for everything but `active`; the word decides.
pub fn parse_is_active(out: &Output) -> Active {
    match out.stdout.trim() {
        "active" | "reloading" => Active::Active,
        "activating" => Active::Activating,
        "deactivating" => Active::Deactivating,
        "inactive" => Active::Inactive,
        "failed" => Active::Failed,
        "" => Active::Other(first_text(&out.stderr).unwrap_or_else(|| "no answer".to_string())),
        other => Active::Other(other.to_string()),
    }
}

/// stderr trimmed, or None when there is none.
fn first_text(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Why a command counts as failed, in systemctl's own words when it gave any.
fn failure_text(verb: Verb, unit: &str, result: &Result<Output, String>) -> Option<String> {
    match result {
        Err(e) => Some(e.clone()),
        Ok(out) if out.code == Some(0) => None,
        Ok(out) => Some(first_text(&out.stderr).or_else(|| first_text(&out.stdout)).unwrap_or_else(|| {
            let how = out.code.map(|c| format!("exit code {c}")).unwrap_or_else(|| "a signal".to_string());
            format!("{} ended with {how} and printed nothing.", command_line(&verb_args(verb, unit)))
        })),
    }
}

/// What the switch shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Nothing heard from systemd yet (the first answer takes a moment).
    Checking,
    Off,
    Starting,
    On,
    Stopping,
    /// systemd reports the unit as failed. The text says why, as far as this app knows.
    Failed(String),
    /// The switch cannot work here: not Linux, no systemctl, no user name.
    Unavailable(String),
}

impl State {
    pub fn headline(&self) -> &'static str {
        match self {
            State::Checking => "Checking the pen service",
            State::Off => "Pen service is off",
            State::Starting => "Pen service is starting",
            State::On => "Pen service is on",
            State::Stopping => "Pen service is stopping",
            State::Failed(_) => "Pen service failed",
            State::Unavailable(_) => "Service switch not available",
        }
    }

    /// The word next to the switch, so its position is never the only signal.
    pub fn switch_word(&self) -> &'static str {
        match self {
            State::On | State::Stopping => "On",
            State::Off | State::Starting | State::Failed(_) => "Off",
            State::Checking | State::Unavailable(_) => "\u{2013}",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The user asked for this; the command has not finished yet.
    Requested(Verb),
    /// The command finished (or could not be started).
    Finished(Verb, Result<Output, String>),
    /// An `is-active` answer (or the failure to get one).
    Polled(Result<Output, String>),
    /// An `is-enabled` answer (or the failure to get one).
    BootPolled(Result<Output, String>),
}

/// The state machine. The switch follows what systemd last said; a request only adds "…ing" until it finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    unit: String,
    /// Fixed for this run: not Linux, no systemctl, no user name.
    unavailable: Option<String>,
    /// The last `is-active` could not be run. Cleared by the next one that can.
    poll_error: Option<String>,
    observed: Option<Active>,
    /// Whether the unit starts at boot, from the last `is-enabled`. None: not known (yet).
    boot: Option<bool>,
    pending: Option<Verb>,
    /// The last command that failed: (what was asked, systemctl's stderr). Cleared by the next request.
    error: Option<(Verb, String)>,
}

impl Control {
    pub fn new(unit: impl Into<String>) -> Control {
        Control { unit: unit.into(), unavailable: None, poll_error: None, observed: None, boot: None, pending: None, error: None }
    }

    pub fn unavailable(reason: impl Into<String>) -> Control {
        Control { unavailable: Some(reason.into()), ..Control::new("") }
    }

    /// A fixed state for development and screenshots (`FACET_FAKE_SERVICE`). No command is ever run for it.
    pub fn fake(spec: &str) -> Option<Control> {
        let (word, reason) = match spec.split_once(':') {
            Some((w, r)) => (w, Some(r.trim().to_string())),
            None => (spec, None),
        };
        let mut c = Control::new(unit_name("user"));
        match word.trim() {
            "on" => c.observed = Some(Active::Active),
            "off" => c.observed = Some(Active::Inactive),
            "starting" => c.observed = Some(Active::Activating),
            "stopping" => c.observed = Some(Active::Deactivating),
            "checking" => {}
            "failed" => {
                c.observed = Some(Active::Failed);
                c.error = reason.map(|r| (Verb::Start, r));
            }
            "start-refused" => {
                c.observed = Some(Active::Inactive);
                c.error = Some((Verb::Start, reason.unwrap_or_else(|| "Failed to start: Access denied".to_string())));
            }
            "unavailable" => return Some(Control::unavailable(reason.unwrap_or_else(|| "systemctl was not found on PATH.".to_string()))),
            _ => return None,
        }
        Some(c)
    }

    pub fn state(&self) -> State {
        if let Some(reason) = self.unavailable.as_ref().or(self.poll_error.as_ref()) {
            return State::Unavailable(reason.clone());
        }
        match (self.pending, &self.observed) {
            (Some(Verb::Start | Verb::Restart), _) => State::Starting,
            (Some(Verb::Stop), _) => State::Stopping,
            (_, None) => State::Checking,
            (_, Some(Active::Active)) => State::On,
            (_, Some(Active::Activating)) => State::Starting,
            (_, Some(Active::Deactivating)) => State::Stopping,
            (_, Some(Active::Inactive)) => State::Off,
            (_, Some(Active::Failed)) => State::Failed(match &self.error {
                Some((_, text)) => text.clone(),
                None => format!("systemd reports {} as failed. `journalctl -u {}` has the reason.", self.unit, self.unit),
            }),
            (_, Some(Active::Other(text))) => State::Unavailable(format!("{} answered: {text}", command_line(&is_active_args(&self.unit)))),
        }
    }

    /// One line under the headline. A failure whose stderr is shown in full elsewhere is not repeated here.
    pub fn detail(&self, service: &Service) -> String {
        match (self.state(), &self.error) {
            (State::Failed(_), Some(_)) => format!("systemd reports {} as failed.", self.unit),
            (state, _) => detail(&state, service, &self.unit),
        }
    }

    /// The last command that did not work, in systemctl's own words. Shown as it is.
    pub fn error(&self) -> Option<(Verb, &str)> {
        self.error.as_ref().map(|(v, t)| (*v, t.as_str()))
    }

    /// What tapping the switch would ask for. None: the switch is disabled (busy, unknown or unavailable).
    pub fn toggle_verb(&self) -> Option<Verb> {
        match self.state() {
            State::On => Some(Verb::Stop),
            State::Off | State::Failed(_) => Some(Verb::Start),
            State::Checking | State::Starting | State::Stopping | State::Unavailable(_) => None,
        }
    }

    /// Whether the service starts at boot, as systemd last said. None: not known.
    pub fn boot(&self) -> Option<bool> {
        self.boot
    }

    /// What ticking "Start at boot" would ask for. None: unknown, unavailable, or a request is running.
    pub fn boot_toggle_verb(&self) -> Option<Verb> {
        if self.pending.is_some() || matches!(self.state(), State::Unavailable(_)) {
            return None;
        }
        self.boot.map(|on| if on { Verb::Disable } else { Verb::Enable })
    }

    pub fn can_restart(&self) -> bool {
        matches!(self.state(), State::On | State::Failed(_))
    }

    /// True when the knob sits on the "on" side. It follows systemd, not the user's wish.
    pub fn switch_on(&self) -> bool {
        matches!(self.state(), State::On | State::Stopping)
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Requested(verb) => {
                self.pending = Some(verb);
                self.error = None;
            }
            Event::Finished(verb, result) => {
                self.pending = None;
                self.error = failure_text(verb, &self.unit, &result).map(|t| (verb, t));
            }
            Event::Polled(Ok(out)) => {
                self.observed = Some(parse_is_active(&out));
                self.poll_error = None;
            }
            Event::BootPolled(result) => {
                // A failed is-enabled only hides the checkbox's state; the service switch does not depend on it.
                self.boot = result.ok().and_then(|o| parse_is_enabled(&o));
            }
            Event::Polled(Err(e)) => {
                // systemctl cannot be run right now: nothing is known, so nothing can be switched.
                // The next poll that works brings the switch back.
                self.poll_error = Some(e);
            }
        }
    }
}

/// Can the switch work on this machine at all? Ok: the unit name. Err: the reason, for the user.
pub fn availability(is_linux: bool, os: &str, user: Option<String>, systemctl_on_path: bool) -> Result<String, String> {
    if !is_linux {
        return Err(format!("The pen service is a Linux systemd unit. This is {os}, so there is nothing to switch here."));
    }
    let user = user.filter(|u| !u.is_empty()).ok_or_else(|| "USER is not set, so the unit name facetd@<user>.service is unknown.".to_string())?;
    if !systemctl_on_path {
        return Err("systemctl was not found on PATH.".to_string());
    }
    Ok(unit_name(&user))
}

/// The OS name as people write it.
pub fn os_name(consts_os: &str) -> &str {
    match consts_os {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    }
}

/// How the switch is wired for this run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Start the worker: this is the only case in which systemctl is ever run.
    Live(Control),
    /// Show this and run nothing. `fake`: the state came from `FACET_FAKE_SERVICE`.
    Fixed { control: Control, fake: bool },
}

/// `fake`: the value of `FACET_FAKE_SERVICE`. `screenshot`: this is a `FACET_SHOT` run, which never runs commands.
pub fn plan(fake: Option<&str>, screenshot: bool, available: Result<String, String>) -> Plan {
    if let Some(spec) = fake {
        // Asking for a fake state means "run nothing", also when the word is not one this app knows.
        let control = Control::fake(spec).unwrap_or_else(|| Control::unavailable(format!("FACET_FAKE_SERVICE=\"{spec}\" is not a state this app knows.")));
        return Plan::Fixed { control, fake: true };
    }
    match available {
        Err(reason) => Plan::Fixed { control: Control::unavailable(reason), fake: false },
        Ok(_) if screenshot => Plan::Fixed { control: Control::unavailable("Screenshot run: systemctl is never called."), fake: false },
        Ok(unit) => Plan::Live(Control::new(unit)),
    }
}

/// Is there a file called `program` in one of the PATH directories? Looks only; runs nothing.
pub fn on_path(path_var: Option<String>, program: &str) -> bool {
    path_var.is_some_and(|p| std::env::split_paths(&p).any(|dir| dir.join(program).is_file()))
}

/// One line under the headline: what systemd says, checked against what status.json says.
pub fn detail(state: &State, service: &Service, unit: &str) -> String {
    match (state, service) {
        (State::Unavailable(reason), _) => reason.clone(),
        (State::Failed(reason), _) => reason.clone(),
        (State::Checking, _) => format!("Asking systemd about {unit}."),
        (State::Starting, _) => format!("systemd is starting {unit}."),
        (State::Stopping, _) => format!("systemd is stopping {unit}."),
        (State::On, Service::Live { status, age_ms }) => {
            format!("{unit} \u{00B7} facetd {} \u{00B7} status written {} ago", status.facetd_version, human_age(*age_ms))
        }
        (State::On, Service::Stale { age_ms, .. }) => {
            format!("systemd says {unit} is active, but its status file was last written {} ago.", human_age(*age_ms))
        }
        (State::On, Service::Missing) => format!("systemd says {unit} is active, but there is no status file yet."),
        (State::On, Service::Unreadable(e)) => format!("systemd says {unit} is active, but its status file is not readable: {e}"),
        // Right after a stop the last snapshot is still fresh for a few seconds; that is not a contradiction.
        (State::Off, Service::Live { age_ms, .. }) => format!("{unit} is inactive. Its last status was written {} ago.", human_age(*age_ms)),
        (State::Off, _) => format!("{unit} is inactive. The pen works as a plain pen: no scroll, zoom or modes."),
    }
}

/// Ask once and feed the answer to the state machine.
pub fn poll_once(control: &Mutex<Control>, runner: &dyn Runner) {
    let unit = control.lock().unwrap().unit.clone();
    let result = runner.run(SYSTEMCTL, &is_active_args(&unit), POLL_TIMEOUT);
    let boot = runner.run(SYSTEMCTL, &is_enabled_args(&unit), POLL_TIMEOUT);
    let mut c = control.lock().unwrap();
    c.apply(Event::Polled(result));
    c.apply(Event::BootPolled(boot));
}

/// Run one request to the end, then ask systemd where things stand. The lock is not held while commands run,
/// and the request stays pending until the answer is in: the outcome and the new state arrive together.
pub fn run_verb(control: &Mutex<Control>, runner: &dyn Runner, verb: Verb) {
    let unit = {
        let mut c = control.lock().unwrap();
        c.apply(Event::Requested(verb));
        c.unit.clone()
    };
    let result = runner.run(SYSTEMCTL, &verb_args(verb, &unit), VERB_TIMEOUT);
    let readback = runner.run(SYSTEMCTL, &is_active_args(&unit), POLL_TIMEOUT);
    let boot = runner.run(SYSTEMCTL, &is_enabled_args(&unit), POLL_TIMEOUT);
    let mut c = control.lock().unwrap();
    c.apply(Event::Finished(verb, result));
    c.apply(Event::Polled(readback));
    c.apply(Event::BootPolled(boot));
}

/// The UI's handle: a snapshot to render and a way to ask. All commands run on the worker thread.
pub struct Handle {
    shared: Arc<Mutex<Control>>,
    /// None: nothing is ever run (unavailable, a fake state, or a screenshot run).
    tx: Option<mpsc::Sender<Verb>>,
}

impl Handle {
    /// A handle that only shows `control`. Requests are ignored.
    pub fn fixed(control: Control) -> Handle {
        Handle { shared: Arc::new(Mutex::new(control)), tx: None }
    }

    /// Start the worker: ask now, then every `POLL_EVERY`, and run requests as they come.
    /// `changed` is called after every update (the UI uses it to repaint).
    pub fn spawn(control: Control, runner: Box<dyn Runner>, changed: impl Fn() + Send + 'static) -> Handle {
        let shared = Arc::new(Mutex::new(control));
        let (tx, rx) = mpsc::channel::<Verb>();
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("facet-systemctl".into())
            .spawn(move || {
                poll_once(&worker, runner.as_ref());
                changed();
                loop {
                    match rx.recv_timeout(POLL_EVERY) {
                        Ok(verb) => run_verb(&worker, runner.as_ref(), verb),
                        Err(mpsc::RecvTimeoutError::Timeout) => poll_once(&worker, runner.as_ref()),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    changed();
                }
            })
            .expect("worker thread starts");
        Handle { shared, tx: Some(tx) }
    }

    pub fn snapshot(&self) -> Control {
        self.shared.lock().unwrap().clone()
    }

    /// True when requests go somewhere.
    #[cfg(test)]
    pub fn is_live(&self) -> bool {
        self.tx.is_some()
    }

    /// Ask for `verb`. The snapshot turns to Starting/Stopping at once; the worker does the rest.
    pub fn request(&self, verb: Verb) {
        if let Some(tx) = &self.tx {
            let mut c = self.shared.lock().unwrap();
            c.apply(Event::Requested(verb));
            if tx.send(verb).is_err() {
                // Nobody is left to run it: say so instead of showing "starting" for ever.
                c.apply(Event::Finished(verb, Err("The service worker has stopped. Close and reopen Facet.".to_string())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const UNIT: &str = "facetd@user.service";

    fn out(code: i32, stdout: &str, stderr: &str) -> Result<Output, String> {
        Ok(Output { code: Some(code), stdout: stdout.into(), stderr: stderr.into() })
    }

    /// Answers from a script and records every command line it was asked to run.
    struct Fake {
        answers: Mutex<VecDeque<Result<Output, String>>>,
        calls: Arc<Mutex<Vec<String>>>,
        /// Told when the runner is dropped, which is when the worker that owns it has ended.
        dropped: Option<mpsc::Sender<()>>,
        /// Called at the start of every run (to look at the state while a command is "running").
        during: Option<Box<dyn Fn(&str) + Send>>,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            if let Some(tx) = &self.dropped {
                let _ = tx.send(());
            }
        }
    }

    impl Fake {
        fn new(answers: Vec<Result<Output, String>>) -> (Fake, Arc<Mutex<Vec<String>>>) {
            let calls = Arc::new(Mutex::new(vec![]));
            (Fake { answers: Mutex::new(answers.into()), calls: calls.clone(), dropped: None, during: None }, calls)
        }
    }

    impl Runner for Fake {
        fn run(&self, program: &str, args: &[String], timeout: Duration) -> Result<Output, String> {
            assert!(timeout >= POLL_TIMEOUT, "every command gets a deadline");
            let line = format!("{program} {}", args.join(" "));
            // The start-at-boot readback rides along with every is-active; it is scripted apart so the
            // service-switch scripts above stay about the service. Its own test drives Control directly.
            if args.first().map(String::as_str) == Some("is-enabled") {
                return out(0, "enabled\n", "");
            }
            if let Some(during) = &self.during {
                during(&line);
            }
            self.calls.lock().unwrap().push(line);
            self.answers.lock().unwrap().pop_front().unwrap_or_else(|| out(3, "inactive\n", ""))
        }
    }

    fn observed(word: &str) -> Control {
        let mut c = Control::new(UNIT);
        c.apply(Event::Polled(out(if word == "active" { 0 } else { 3 }, &format!("{word}\n"), "")));
        c
    }

    #[test]
    fn command_lines_are_exact() {
        assert_eq!(unit_name("user"), UNIT);
        assert_eq!(is_active_args(UNIT), ["is-active", UNIT]);
        assert_eq!(verb_args(Verb::Start, UNIT), ["start", UNIT]);
        assert_eq!(verb_args(Verb::Stop, UNIT), ["stop", UNIT]);
        assert_eq!(verb_args(Verb::Restart, UNIT), ["restart", UNIT]);
        assert_eq!(command_line(&verb_args(Verb::Stop, UNIT)), "systemctl stop facetd@user.service");
    }

    #[test]
    fn is_active_output_is_parsed_by_its_word_not_its_exit_code() {
        let p = |code, so: &str, se: &str| parse_is_active(&Output { code: Some(code), stdout: so.into(), stderr: se.into() });
        assert_eq!(p(0, "active\n", ""), Active::Active);
        assert_eq!(p(0, "reloading\n", ""), Active::Active);
        assert_eq!(p(3, "inactive\n", ""), Active::Inactive);
        assert_eq!(p(3, "activating\n", ""), Active::Activating);
        assert_eq!(p(3, "deactivating\n", ""), Active::Deactivating);
        assert_eq!(p(3, "failed\n", ""), Active::Failed);
        assert_eq!(p(4, "unknown\n", ""), Active::Other("unknown".into()));
        assert_eq!(p(1, "", "System has not been booted with systemd as init system (PID 1).\n"), Active::Other("System has not been booted with systemd as init system (PID 1).".into()));
        assert_eq!(p(1, "", ""), Active::Other("no answer".into()));
    }

    #[test]
    fn states_follow_what_systemd_says() {
        assert_eq!(Control::new(UNIT).state(), State::Checking);
        assert_eq!(observed("active").state(), State::On);
        assert_eq!(observed("inactive").state(), State::Off);
        assert_eq!(observed("activating").state(), State::Starting);
        assert_eq!(observed("deactivating").state(), State::Stopping);
        assert!(matches!(observed("failed").state(), State::Failed(r) if r.contains("journalctl -u facetd@user.service")));
        assert!(matches!(observed("unknown").state(), State::Unavailable(r) if r.contains("is-active") && r.contains("unknown")));
    }

    #[test]
    fn the_switch_offers_the_opposite_and_is_disabled_while_busy_or_unknown() {
        assert_eq!(observed("active").toggle_verb(), Some(Verb::Stop));
        assert_eq!(observed("inactive").toggle_verb(), Some(Verb::Start));
        assert_eq!(observed("failed").toggle_verb(), Some(Verb::Start));
        for c in [Control::new(UNIT), observed("activating"), observed("deactivating"), Control::unavailable("no")] {
            assert_eq!(c.toggle_verb(), None, "{:?}", c.state());
            assert!(!c.can_restart());
        }
        assert!(observed("active").can_restart() && observed("failed").can_restart());
        assert!(!observed("inactive").can_restart(), "restart would start a stopped service; that is the switch's job");
        assert!(observed("active").switch_on() && !observed("inactive").switch_on() && !observed("failed").switch_on());
        assert_eq!((observed("active").state().switch_word(), observed("failed").state().switch_word()), ("On", "Off"));
    }

    #[test]
    fn a_start_that_works_goes_off_starting_on() {
        let (fake, calls) = Fake::new(vec![out(3, "inactive\n", ""), out(0, "", ""), out(0, "active\n", "")]);
        let control = Mutex::new(Control::new(UNIT));
        poll_once(&control, &fake);
        assert_eq!(control.lock().unwrap().state(), State::Off);
        // what the UI does on a tap
        control.lock().unwrap().apply(Event::Requested(Verb::Start));
        assert_eq!(control.lock().unwrap().state(), State::Starting);
        assert_eq!(control.lock().unwrap().toggle_verb(), None, "no second tap while busy");
        run_verb(&control, &fake, Verb::Start);
        let c = control.lock().unwrap().clone();
        assert_eq!(c.state(), State::On);
        assert_eq!(c.error(), None);
        assert_eq!(*calls.lock().unwrap(), ["systemctl is-active facetd@user.service", "systemctl start facetd@user.service", "systemctl is-active facetd@user.service"]);
    }

    #[test]
    fn a_refused_stop_shows_stderr_and_leaves_the_switch_where_systemd_says() {
        let refused = "Failed to stop facetd@user.service: Interactive authentication required.\nSee system logs and 'systemctl status facetd@user.service' for details.\n";
        let (fake, calls) = Fake::new(vec![out(0, "active\n", ""), out(1, "", refused), out(0, "active\n", "")]);
        let control = Mutex::new(Control::new(UNIT));
        poll_once(&control, &fake);
        run_verb(&control, &fake, Verb::Stop);
        let c = control.lock().unwrap().clone();
        assert_eq!(c.state(), State::On, "still on: that is what systemd says");
        assert!(c.switch_on());
        assert_eq!(c.error(), Some((Verb::Stop, refused.trim())));
        assert_eq!(calls.lock().unwrap()[1], "systemctl stop facetd@user.service");
        // the next request clears the old error
        let mut c = c;
        c.apply(Event::Requested(Verb::Stop));
        assert_eq!(c.error(), None);
        assert_eq!(c.state(), State::Stopping);
    }

    #[test]
    fn a_start_that_fails_ends_in_failed_with_the_reason() {
        let why = "Job for facetd@user.service failed because the control process exited with error code.";
        let (fake, _) = Fake::new(vec![out(1, "", why), out(3, "failed\n", "")]);
        let control = Mutex::new(observed("inactive"));
        run_verb(&control, &fake, Verb::Start);
        let c = control.lock().unwrap().clone();
        assert_eq!(c.state(), State::Failed(why.to_string()));
        assert_eq!(c.toggle_verb(), Some(Verb::Start), "the switch can try again");
        // a later poll that says inactive puts the switch at Off and keeps the message
        let mut c = c;
        c.apply(Event::Polled(out(3, "inactive\n", "")));
        assert_eq!(c.state(), State::Off);
        assert_eq!(c.error(), Some((Verb::Start, why)));
    }

    #[test]
    fn restart_runs_restart_and_reads_back() {
        let (fake, calls) = Fake::new(vec![out(0, "", ""), out(0, "active\n", "")]);
        let control = Mutex::new(observed("active"));
        run_verb(&control, &fake, Verb::Restart);
        assert_eq!(control.lock().unwrap().state(), State::On);
        assert_eq!(*calls.lock().unwrap(), ["systemctl restart facetd@user.service", "systemctl is-active facetd@user.service"]);
    }

    #[test]
    fn failures_without_stderr_still_say_something() {
        let mut c = observed("active");
        c.apply(Event::Finished(Verb::Stop, out(1, "", "")));
        assert_eq!(c.error().unwrap().1, "systemctl stop facetd@user.service ended with exit code 1 and printed nothing.");
        c.apply(Event::Finished(Verb::Stop, Ok(Output { code: None, ..Default::default() })));
        assert!(c.error().unwrap().1.contains("a signal"));
        c.apply(Event::Finished(Verb::Stop, Err("could not run systemctl: No such file or directory".into())));
        assert!(c.error().unwrap().1.contains("could not run systemctl"));
    }

    #[test]
    fn a_systemctl_that_cannot_be_started_makes_the_switch_unavailable() {
        let (fake, _) = Fake::new(vec![Err("could not run systemctl: No such file or directory (os error 2)".into())]);
        let control = Mutex::new(Control::new(UNIT));
        poll_once(&control, &fake);
        let c = control.lock().unwrap().clone();
        assert!(matches!(c.state(), State::Unavailable(r) if r.contains("could not run systemctl")));
        assert_eq!(c.toggle_verb(), None);
    }

    #[test]
    fn availability_names_the_reason() {
        assert_eq!(availability(true, "linux", Some("user".into()), true), Ok(UNIT.to_string()));
        assert!(availability(false, os_name("macos"), Some("user".into()), true).unwrap_err().contains("This is macOS"));
        assert_eq!(os_name("freebsd"), "freebsd");
        assert!(availability(true, "linux", None, true).unwrap_err().contains("USER is not set"));
        assert!(availability(true, "linux", Some(String::new()), true).unwrap_err().contains("USER is not set"));
        assert!(availability(true, "linux", Some("user".into()), false).unwrap_err().contains("not found on PATH"));
    }

    #[test]
    fn only_an_available_non_screenshot_run_without_a_fake_state_goes_live() {
        let ok = || Ok::<String, String>(UNIT.to_string());
        assert_eq!(plan(None, false, ok()), Plan::Live(Control::new(UNIT)));
        // a screenshot run never runs systemctl, even on a machine where it would work
        assert!(matches!(plan(None, true, ok()), Plan::Fixed { control, fake: false } if matches!(control.state(), State::Unavailable(r) if r.contains("Screenshot run"))));
        // not available: show why
        assert!(matches!(plan(None, false, Err("no".into())), Plan::Fixed { control, fake: false } if control.state() == State::Unavailable("no".into())));
        // a fake state wins everywhere and is marked as fake
        for shot in [false, true] {
            assert!(matches!(plan(Some("on"), shot, ok()), Plan::Fixed { control, fake: true } if control.state() == State::On));
            assert!(matches!(plan(Some("failed: x"), shot, Err("no".into())), Plan::Fixed { fake: true, .. }));
        }
        // an unknown fake word still means "run nothing"
        assert!(matches!(plan(Some("banana"), false, ok()), Plan::Fixed { control, fake: true } if matches!(control.state(), State::Unavailable(r) if r.contains("banana"))));
    }

    #[test]
    fn on_path_looks_for_a_file_and_runs_nothing() {
        let dir = std::env::temp_dir().join(format!("facet-app-on-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pretend-tool"), "").unwrap();
        let path = std::env::join_paths([std::path::PathBuf::from("/nonexistent-dir"), dir.clone()]).unwrap().into_string().unwrap();
        assert!(on_path(Some(path.clone()), "pretend-tool"));
        assert!(!on_path(Some(path), "another-tool"));
        assert!(!on_path(None, "pretend-tool"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fake_states_for_screenshots() {
        assert_eq!(Control::fake("on").unwrap().state(), State::On);
        assert_eq!(Control::fake("off").unwrap().state(), State::Off);
        assert_eq!(Control::fake("starting").unwrap().state(), State::Starting);
        assert_eq!(Control::fake("stopping").unwrap().state(), State::Stopping);
        assert_eq!(Control::fake("checking").unwrap().state(), State::Checking);
        assert_eq!(Control::fake("failed: exit 1").unwrap().state(), State::Failed("exit 1".into()));
        assert!(matches!(Control::fake("failed").unwrap().state(), State::Failed(r) if r.contains("journalctl")));
        let refused = Control::fake("start-refused").unwrap();
        assert_eq!(refused.state(), State::Off);
        assert!(refused.error().is_some());
        assert_eq!(Control::fake("unavailable: no systemd").unwrap().state(), State::Unavailable("no systemd".into()));
        assert_eq!(Control::fake("banana"), None);
    }

    #[test]
    fn a_fixed_handle_never_sends_anything() {
        let h = Handle::fixed(Control::fake("off").unwrap());
        assert!(!h.is_live());
        h.request(Verb::Start);
        assert_eq!(h.snapshot().state(), State::Off, "nothing was asked, nothing changed");
    }

    #[test]
    fn the_worker_polls_runs_a_request_and_stops_when_the_handle_is_dropped() {
        let (mut fake, calls) = Fake::new(vec![out(3, "inactive\n", ""), out(0, "", ""), out(0, "active\n", "")]);
        let (gone_tx, gone_rx) = mpsc::channel();
        fake.dropped = Some(gone_tx);
        let (seen_tx, seen_rx) = mpsc::channel();
        let h = Handle::spawn(Control::new(UNIT), Box::new(fake), move || {
            let _ = seen_tx.send(());
        });
        seen_rx.recv_timeout(Duration::from_secs(5)).expect("first poll");
        assert_eq!(h.snapshot().state(), State::Off);
        h.request(Verb::Start);
        seen_rx.recv_timeout(Duration::from_secs(5)).expect("request handled");
        assert_eq!(h.snapshot().state(), State::On);
        assert_eq!(calls.lock().unwrap()[..3], ["systemctl is-active facetd@user.service", "systemctl start facetd@user.service", "systemctl is-active facetd@user.service"]);
        drop(h);
        gone_rx.recv_timeout(Duration::from_secs(5)).expect("the worker ends and drops its runner once the handle is gone");
    }

    #[test]
    fn the_request_stays_pending_until_the_readback_is_in() {
        let control = Arc::new(Mutex::new(observed("inactive")));
        let (mut fake, _) = Fake::new(vec![out(0, "", ""), out(0, "active\n", "")]);
        let seen = Arc::new(Mutex::new(vec![]));
        let (watch, log) = (control.clone(), seen.clone());
        // What a repaint would show while each command runs.
        fake.during = Some(Box::new(move |line| log.lock().unwrap().push((line.to_string(), watch.lock().unwrap().state()))));
        run_verb(&control, &fake, Verb::Start);
        assert_eq!(
            *seen.lock().unwrap(),
            [("systemctl start facetd@user.service".to_string(), State::Starting), ("systemctl is-active facetd@user.service".to_string(), State::Starting)],
            "never Off-and-tappable between the command and its readback"
        );
        assert_eq!(control.lock().unwrap().state(), State::On);
    }

    #[test]
    fn a_poll_that_cannot_run_is_forgotten_when_the_next_one_works() {
        let mut c = observed("active");
        c.apply(Event::Polled(Err("could not run systemctl: Resource temporarily unavailable".into())));
        assert!(matches!(c.state(), State::Unavailable(r) if r.contains("temporarily")));
        assert_eq!(c.toggle_verb(), None);
        c.apply(Event::Polled(out(0, "active\n", "")));
        assert_eq!(c.state(), State::On, "the switch comes back");
        // a machine where the switch can never work stays unavailable whatever a poll says
        let mut fixed = Control::unavailable("not Linux");
        fixed.apply(Event::Polled(out(0, "active\n", "")));
        assert_eq!(fixed.state(), State::Unavailable("not Linux".into()));
    }

    #[test]
    fn a_request_with_no_worker_left_says_so() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        let h = Handle { shared: Arc::new(Mutex::new(observed("inactive"))), tx: Some(tx) };
        h.request(Verb::Start);
        let c = h.snapshot();
        assert_eq!(c.state(), State::Off, "not stuck on Starting");
        assert!(c.error().unwrap().1.contains("worker has stopped"));
    }

    /// The real runner, on harmless commands only (never systemctl): exit code, output, deadline.
    #[cfg(unix)]
    #[test]
    fn the_os_runner_returns_output_and_stops_a_command_that_hangs() {
        let sh = |script: &str, timeout| OsRunner.run("/bin/sh", &["-c".to_string(), script.to_string()], timeout);
        let done = sh("echo inactive; echo why >&2; exit 3", Duration::from_secs(10)).unwrap();
        assert_eq!((done.code, done.stdout.as_str(), done.stderr.as_str()), (Some(3), "inactive\n", "why\n"));
        let started = std::time::Instant::now();
        let hung = sh("sleep 30", Duration::from_millis(200)).unwrap_err();
        assert!(hung.contains("did not finish within"), "{hung}");
        assert!(started.elapsed() < Duration::from_secs(5), "stopped at the deadline, not after 30 s");
        assert!(OsRunner.run("/nonexistent/facet-no-such-program", &[], Duration::from_secs(1)).unwrap_err().contains("could not run"));
    }

    #[test]
    fn detail_checks_systemd_against_the_status_file() {
        let healthy = crate::service::classify(Ok(Some(include_str!("../fixtures/status-healthy.json"))), 1_797_280_003_000);
        let stale = crate::service::classify(Ok(Some(include_str!("../fixtures/status-stale.json"))), 1_797_280_003_000);
        assert_eq!(detail(&State::On, &healthy, UNIT), "facetd@user.service \u{00B7} facetd 0.1.0 \u{00B7} status written 3 s ago");
        assert!(detail(&State::On, &stale, UNIT).contains("but its status file was last written"));
        assert!(detail(&State::On, &Service::Missing, UNIT).contains("no status file yet"));
        assert_eq!(detail(&State::Off, &healthy, UNIT), "facetd@user.service is inactive. Its last status was written 3 s ago.");
        assert!(detail(&State::Off, &Service::Missing, UNIT).contains("plain pen"));
        assert_eq!(detail(&State::Unavailable("why".into()), &healthy, UNIT), "why");
        assert_eq!(detail(&State::Failed("because".into()), &healthy, UNIT), "because");
        // with stderr on show, the line under the headline does not repeat it
        assert_eq!(Control::fake("failed: exit 1").unwrap().detail(&healthy), "systemd reports facetd@user.service as failed.");
        assert!(Control::fake("failed").unwrap().detail(&healthy).contains("journalctl"));
        assert!(Control::fake("on").unwrap().detail(&healthy).contains("facetd 0.1.0"));
    }

    fn word(word: &str) -> Output {
        Output { code: Some(if word == "enabled" { 0 } else { 1 }), stdout: format!("{word}\n"), stderr: String::new() }
    }

    #[test]
    fn start_at_boot_follows_is_enabled_and_asks_for_the_opposite() {
        assert_eq!(parse_is_enabled(&word("enabled")), Some(true));
        assert_eq!(parse_is_enabled(&word("disabled")), Some(false));
        assert_eq!(parse_is_enabled(&word("static")), None);
        let mut c = Control::new(unit_name("user"));
        c.apply(Event::Polled(Ok(word("active"))));
        assert_eq!(c.boot_toggle_verb(), None, "unknown until is-enabled answers");
        c.apply(Event::BootPolled(Ok(word("disabled"))));
        assert_eq!((c.boot(), c.boot_toggle_verb()), (Some(false), Some(Verb::Enable)));
        c.apply(Event::Requested(Verb::Enable));
        assert_eq!(c.state(), State::On, "a boot request does not make the service look like it is starting");
        assert_eq!(c.boot_toggle_verb(), None, "busy while the request runs");
        c.apply(Event::Finished(Verb::Enable, Ok(word("enabled"))));
        c.apply(Event::BootPolled(Ok(word("enabled"))));
        assert_eq!((c.boot(), c.boot_toggle_verb()), (Some(true), Some(Verb::Disable)));
        c.apply(Event::BootPolled(Err("no systemctl".into())));
        assert_eq!(c.boot(), None);
        assert_eq!(c.state(), State::On, "a failed is-enabled leaves the service switch alone");
    }

    #[test]
    fn boot_verbs_are_systemctl_enable_and_disable() {
        assert_eq!(verb_args(Verb::Enable, "facetd@user.service"), vec!["enable", "facetd@user.service"]);
        assert_eq!(verb_args(Verb::Disable, "facetd@user.service"), vec!["disable", "facetd@user.service"]);
        assert!(Verb::Enable.is_boot() && !Verb::Start.is_boot());
    }
}
