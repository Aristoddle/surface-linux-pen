//! install_facet: installs Facet, switches it on for you, upgrades it in place, or removes it.
//!
//!   sudo ./install_facet               install (or upgrade) and switch on for the user who ran sudo
//!   sudo ./install_facet --uninstall   switch off and remove every installed file (settings in ~/.config/facet stay)
//!   ./install_facet --help
//!
//! Environment: PREFIX (default /usr/local), SYSCONFDIR (default /etc), DESTDIR (staged install for packagers:
//! files only, nothing switched on, no root needed).
//!
//! The release build carries every file it installs (feature "embed"); a source build takes the two compiled
//! programs from its own directory (target/release) and the rest from the source tree it was built from.

use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A file the installer writes. `templ`: `@BINDIR@` is replaced with the install's bin directory.
struct Item {
    dest: &'static str,
    mode: u32,
    templ: bool,
    body: Body,
}

enum Body {
    Text(&'static str),
    /// A compiled program: embedded in release builds, else read beside this executable.
    Program(&'static str),
}

macro_rules! text {
    ($p:literal) => {
        Body::Text(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../", $p)))
    };
}

#[cfg(feature = "embed")]
fn embedded(name: &str) -> Option<&'static [u8]> {
    match name {
        "facetd" => Some(include_bytes!(concat!(env!("FACET_PAYLOAD"), "/facetd"))),
        "facet" => Some(include_bytes!(concat!(env!("FACET_PAYLOAD"), "/facet"))),
        _ => None,
    }
}

#[cfg(not(feature = "embed"))]
fn embedded(_: &str) -> Option<&'static [u8]> {
    None
}

/// Every installed file. `{bin}`, `{units}`, `{userunits}`, `{apps}`, `{etc}` are filled from PREFIX/SYSCONFDIR.
fn items() -> Vec<Item> {
    vec![
        Item { dest: "{bin}/facetd", mode: 0o755, templ: false, body: Body::Program("facetd") },
        Item { dest: "{bin}/facet", mode: 0o755, templ: false, body: Body::Program("facet") },
        Item { dest: "{bin}/facet-session", mode: 0o755, templ: false, body: text!("scripts/facet-session.py") },
        Item { dest: "{bin}/facet-gym", mode: 0o755, templ: false, body: text!("gym/gym.py") },
        Item { dest: "{units}/facetd@.service", mode: 0o644, templ: true, body: text!("packaging/facetd@.service") },
        Item { dest: "{userunits}/facet-session.service", mode: 0o644, templ: true, body: text!("packaging/facet-session.service") },
        Item { dest: "{apps}/dev.facet.App.desktop", mode: 0o644, templ: true, body: text!("packaging/dev.facet.App.desktop") },
        Item { dest: "{apps}/dev.facet.Gym.desktop", mode: 0o644, templ: true, body: text!("packaging/dev.facet.Gym.desktop") },
        Item { dest: "{etc}/polkit-1/rules.d/49-facet.rules", mode: 0o644, templ: false, body: text!("packaging/49-facet.rules") },
        Item { dest: "{etc}/libwacom/facet-surface-laptop.tablet", mode: 0o644, templ: false, body: text!("packaging/libwacom/facet-surface-laptop.tablet") },
        Item { dest: "{etc}/libwacom/facet-surface-pen.stylus", mode: 0o644, templ: false, body: text!("packaging/libwacom/facet-surface-pen.stylus") },
    ]
}

struct Layout {
    prefix: String,
    etc: String,
    destdir: String,
}

impl Layout {
    fn from_env() -> Layout {
        let get = |k: &str, d: &str| env::var(k).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| d.to_string());
        Layout { prefix: get("PREFIX", "/usr/local"), etc: get("SYSCONFDIR", "/etc"), destdir: get("DESTDIR", "") }
    }
    fn bin(&self) -> String {
        format!("{}/bin", self.prefix)
    }
    /// The path a file has on the running system (without DESTDIR).
    fn path(&self, dest: &str) -> String {
        dest.replace("{bin}", &self.bin())
            .replace("{units}", &format!("{}/lib/systemd/system", self.prefix))
            .replace("{userunits}", &format!("{}/lib/systemd/user", self.prefix))
            .replace("{apps}", &format!("{}/share/applications", self.prefix))
            .replace("{etc}", &self.etc)
    }
    fn staged(&self, dest: &str) -> PathBuf {
        PathBuf::from(format!("{}{}", self.destdir, self.path(dest)))
    }
}

fn die(msg: &str) -> ! {
    eprintln!("install_facet: {msg}");
    exit(1)
}

fn is_root() -> bool {
    // Effective uid from /proc keeps this std-only.
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("Uid:")).map(|l| l.split_whitespace().nth(2) == Some("0")))
        .unwrap_or(false)
}

/// Run as root: hand the same arguments to sudo, keeping PREFIX/SYSCONFDIR.
fn reexec_with_sudo(args: &[String]) -> ! {
    let me = env::current_exe().unwrap_or_else(|e| die(&format!("cannot find myself: {e}")));
    eprintln!("Facet installs a system service, so it needs root. Asking sudo\u{2026}");
    let mut cmd = Command::new("sudo");
    cmd.arg("--preserve-env=PREFIX,SYSCONFDIR").arg(me).args(args);
    match cmd.status() {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => die(&format!("could not run sudo ({e}). Run: sudo {}", env::args().next().unwrap_or_default())),
    }
}

/// The person installing: the user who ran sudo (or pkexec).
fn target_user() -> Option<String> {
    if let Ok(u) = env::var("SUDO_USER") {
        if !u.is_empty() && u != "root" {
            return Some(u);
        }
    }
    let uid = env::var("PKEXEC_UID").ok()?;
    let out = Command::new("id").args(["-nu", &uid]).output().ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!name.is_empty()).then_some(name)
}

fn program_bytes(name: &str) -> Vec<u8> {
    if let Some(b) = embedded(name) {
        return b.to_vec();
    }
    let dir = env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let p = dir.join(name);
    fs::read(&p).unwrap_or_else(|_| die(&format!("{} is missing. Build first: cargo build --release", p.display())))
}

/// Write via a temporary file and rename, so a running program is replaced, never truncated under it.
fn put(path: &Path, bytes: &[u8], mode: u32) {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir).unwrap_or_else(|e| die(&format!("cannot create {}: {e}", dir.display())));
    let tmp = dir.join(format!(".{}.facet-new", path.file_name().unwrap().to_string_lossy()));
    let res = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
        fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        die(&format!("cannot write {}: {e}", path.display()));
    }
}

/// Runs a command, prints it, and reports whether it worked (failures are printed, not fatal).
fn run(args: &[&str]) -> bool {
    println!("  $ {}", args.join(" "));
    match Command::new(args[0]).args(&args[1..]).status() {
        Ok(s) if s.success() => true,
        Ok(s) => {
            eprintln!("    (exited {})", s.code().map_or("by signal".into(), |c| c.to_string()));
            false
        }
        Err(e) => {
            eprintln!("    ({e})");
            false
        }
    }
}

/// `systemctl --user` as `user`, on that user's own session bus. (`--machine user@` goes through
/// systemd-machined's transient units, which some systems refuse.)
fn user_systemctl(user: &str, verb: &[&str]) -> bool {
    let uid = Command::new("id").args(["-u", user]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let Some(uid) = uid.filter(|u| !u.is_empty()) else { return false };
    let rt = format!("XDG_RUNTIME_DIR=/run/user/{uid}");
    let bus = format!("DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{uid}/bus");
    let mut a = vec!["runuser", "-u", user, "--", "env", &rt, &bus, "systemctl", "--user"];
    a.extend_from_slice(verb);
    run(&a)
}

fn install(l: &Layout, switch_on: bool) {
    for it in items() {
        let bytes = match it.body {
            Body::Text(t) if it.templ => t.replace("@BINDIR@", &l.bin()).into_bytes(),
            Body::Text(t) => t.as_bytes().to_vec(),
            Body::Program(p) => program_bytes(p),
        };
        put(&l.staged(it.dest), &bytes, it.mode);
    }
    println!("Facet {VERSION} installed under {}.", l.prefix);
    if !l.destdir.is_empty() {
        return;
    }
    run(&["systemctl", "daemon-reload"]);
    if Path::new("/usr/bin/libwacom-update-db").exists() {
        run(&["libwacom-update-db"]);
    }
    if !Path::new("/usr/bin/iptsd").exists() && !Path::new("/usr/local/bin/iptsd").exists() {
        eprintln!("warning: iptsd is not installed. Facet reads the pen through iptsd (linux-surface): install it first.");
    }
    let user = match (switch_on, target_user()) {
        (false, _) => return print_manual(),
        (true, None) => {
            eprintln!("Run this with sudo from your own account so Facet knows whose pen it is.");
            return print_manual();
        }
        (true, Some(u)) => u,
    };
    println!("Switching Facet on for {user}:");
    make_config_dir(&user);
    let unit = format!("facetd@{user}");
    let ok = run(&["systemctl", "enable", &unit]) & run(&["systemctl", "restart", &unit]);
    let session = user_systemctl(&user, &["enable", "facet-session"]) & user_systemctl(&user, &["restart", "facet-session"]);
    if !session {
        eprintln!("The session agent could not be started now (are you logged in to a desktop?). It starts at your next login.");
    }
    if ok {
        println!("\nDone. The pen service is on and starts at every boot. Open the settings app with: facet");
        println!("Switch it off or keep it from starting at boot in the settings app, or remove it: ./install_facet --uninstall");
    } else {
        die(&format!("the pen service did not start; see: journalctl -u {unit}"));
    }
}

/// facetd hands its live feed to the owner of ~/.config/facet, so it must exist and be the user's.
fn make_config_dir(user: &str) {
    let home = Command::new("getent")
        .args(["passwd", user])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().split(':').nth(5).map(String::from))
        .filter(|h| !h.is_empty());
    match home {
        Some(h) => {
            run(&["runuser", "-u", user, "--", "mkdir", "-p", &format!("{h}/.config/facet")]);
        }
        None => eprintln!("Could not find {user}'s home; create ~/.config/facet yourself."),
    }
}

fn print_manual() {
    println!("Switch it on for your user:\n  sudo systemctl enable --now facetd@$USER\n  systemctl --user enable --now facet-session");
}

fn uninstall(l: &Layout) {
    if l.destdir.is_empty() {
        if let Some(u) = target_user() {
            user_systemctl(&u, &["disable", "--now", "facet-session"]);
        }
        // Every facetd@<user> instance, whoever installed it.
        let out = Command::new("systemctl").args(["list-units", "--all", "--plain", "--no-legend", "facetd@*"]).output();
        let units: Vec<String> = out
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_whitespace().next().map(String::from)).collect())
            .unwrap_or_default();
        for u in &units {
            run(&["systemctl", "disable", "--now", u]);
        }
    }
    for it in items() {
        let _ = fs::remove_file(l.staged(it.dest));
    }
    if l.destdir.is_empty() {
        run(&["systemctl", "daemon-reload"]);
    }
    println!("Facet removed; the plain pen is back. Your settings stay in ~/.config/facet.");
}

const HELP: &str = "install_facet: install, upgrade or remove Facet (Surface Pen gestures for linux-surface)

  sudo ./install_facet               install or upgrade, and switch it on for you
  sudo ./install_facet --uninstall   switch it off and remove it (settings in ~/.config/facet stay)
  sudo ./install_facet --no-enable   install the files only
  ./install_facet --list             print every file it installs
  ./install_facet --version

Environment: PREFIX (/usr/local), SYSCONFDIR (/etc), DESTDIR (staged install for packagers; no root needed).
";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    if let Some(bad) = args.iter().find(|a| !["--uninstall", "--no-enable", "--list", "--version", "--help", "-h"].contains(&a.as_str())) {
        die(&format!("unknown option {bad}\n\n{HELP}"));
    }
    if has("--help") || has("-h") {
        print!("{HELP}");
        return;
    }
    if has("--version") {
        println!("install_facet {VERSION}");
        return;
    }
    let l = Layout::from_env();
    if has("--list") {
        items().iter().for_each(|it| println!("{}", l.path(it.dest)));
        return;
    }
    if l.destdir.is_empty() && !is_root() {
        reexec_with_sudo(&args);
    }
    if has("--uninstall") {
        uninstall(&l)
    } else {
        install(&l, !has("--no-enable"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_unit_and_desktop_file_names_the_install_bin_dir_after_templating() {
        let l = Layout { prefix: "/opt/x".into(), etc: "/etc".into(), destdir: String::new() };
        for it in items().into_iter().filter(|i| i.templ) {
            let Body::Text(t) = it.body else { panic!("templated program") };
            assert!(t.contains("@BINDIR@"), "{} has nothing to template", it.dest);
            assert!(t.replace("@BINDIR@", &l.bin()).contains("/opt/x/bin/"), "{}", it.dest);
        }
    }

    #[test]
    fn paths_follow_prefix_sysconfdir_and_destdir() {
        let l = Layout { prefix: "/usr".into(), etc: "/etc".into(), destdir: "/tmp/pkg".into() };
        assert_eq!(l.path("{units}/facetd@.service"), "/usr/lib/systemd/system/facetd@.service");
        assert_eq!(l.staged("{etc}/polkit-1/rules.d/49-facet.rules"), PathBuf::from("/tmp/pkg/etc/polkit-1/rules.d/49-facet.rules"));
    }

    #[test]
    fn a_staged_install_writes_every_file_with_its_mode() {
        let dir = env::temp_dir().join(format!("facet-install-test-{}", std::process::id()));
        let l = Layout { prefix: "/usr".into(), etc: "/etc".into(), destdir: dir.to_string_lossy().into() };
        for it in items() {
            if let Body::Text(t) = it.body {
                put(&l.staged(it.dest), t.as_bytes(), it.mode);
                let m = fs::metadata(l.staged(it.dest)).unwrap().permissions().mode() & 0o777;
                assert_eq!(m, it.mode, "{}", it.dest);
            }
        }
        put(&l.staged("{bin}/facet-gym"), b"new", 0o755);
        assert_eq!(fs::read(l.staged("{bin}/facet-gym")).unwrap(), b"new", "reinstall replaces the file");
        fs::remove_dir_all(&dir).unwrap();
    }
}
