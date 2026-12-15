//! The live pen feed: facetd's unix socket (`/run/facet/live.sock`, override `FACET_LIVE`), one
//! `facet_core::PenLive` JSON object per line. A worker thread connects, reads and reconnects with backoff;
//! the UI thread only takes snapshots. `FACET_LIVE_REPLAY=<file.jsonl>` plays a recording instead, each line
//! at its own timestamp.

use facet_core::PenLive;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_SOCKET: &str = "/run/facet/live.sock";
/// Lines kept for readers that fall behind. At one line per 16 ms this is about half a minute.
pub const HISTORY_CAP: usize = 2048;
const BACKOFF_FIRST: Duration = Duration::from_millis(250);
const BACKOFF_MAX: Duration = Duration::from_secs(4);
/// How long a blocked read or sleep waits before checking whether the app is closing.
const WAKE: Duration = Duration::from_millis(200);
/// A real line is under 300 bytes.
const MAX_LINE: usize = 64 * 1024;

/// Where the feed comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Socket(PathBuf),
    Replay(PathBuf),
}

/// `FACET_LIVE_REPLAY` wins; else `FACET_LIVE`; else `/run/facet/live.sock`. Empty values are no values.
pub fn source(env: impl Fn(&str) -> Option<String>) -> Source {
    let get = |k: &str| env(k).filter(|v| !v.is_empty());
    match (get("FACET_LIVE_REPLAY"), get("FACET_LIVE")) {
        (Some(file), _) => Source::Replay(file.into()),
        (None, Some(sock)) => Source::Socket(sock.into()),
        (None, None) => Source::Socket(DEFAULT_SOCKET.into()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feed {
    /// First attempt not finished yet.
    Connecting,
    /// Connected; lines arrive when the pen does something.
    Live,
    /// Not connected, with the reason in plain words. The worker keeps retrying.
    Unavailable(String),
    /// Playing a recording (`done` once the last line has been sent).
    Replay { done: bool },
}

/// Wait before reconnect attempt `n` (0 = the first retry): 250 ms doubling to 4 s.
pub fn backoff(attempt: u32) -> Duration {
    BACKOFF_FIRST.saturating_mul(1u32 << attempt.min(8)).min(BACKOFF_MAX)
}

/// Why connecting failed, for the page.
pub fn connect_reason(path: &Path, e: &std::io::Error) -> String {
    let p = path.display();
    match e.kind() {
        ErrorKind::NotFound => format!("{p} does not exist. The pen service is not running, or it is older than the live feed."),
        ErrorKind::ConnectionRefused => format!("Nothing is listening on {p}. The pen service is not running."),
        ErrorKind::PermissionDenied => format!("No permission to open {p}."),
        _ => format!("Cannot connect to {p}: {e}."),
    }
}

#[derive(Debug)]
struct Shared {
    feed: Feed,
    /// The newest lines, oldest first; the last one is the pen's present state.
    history: VecDeque<PenLive>,
    /// Times a connection (or a replay) began. A reader that sees this change knows the lines before and
    /// after it are not one continuous story.
    connections: u64,
    /// Lines received since the start; the newest line in `history` has number `received - 1`.
    received: u64,
    /// Lines that were not valid `PenLive` JSON, and the last such problem.
    rejected: u64,
    last_problem: Option<String>,
}

/// What the UI reads: the feed state, the newest line and counters.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub feed: Feed,
    pub latest: Option<PenLive>,
    pub connections: u64,
    pub received: u64,
    pub rejected: u64,
    pub last_problem: Option<String>,
}

pub struct Handle {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    source: Source,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Handle {
    /// Start the worker. `wake` is called after every change (the UI asks for a repaint there).
    pub fn spawn(source: Source, wake: impl Fn() + Send + 'static) -> Handle {
        let shared = Arc::new(Mutex::new(Shared { feed: Feed::Connecting, history: VecDeque::new(), connections: 0, received: 0, rejected: 0, last_problem: None }));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker { shared: shared.clone(), stop: stop.clone(), wake: Box::new(wake) };
        let src = source.clone();
        let spawned = std::thread::Builder::new().name("facet-live".into()).spawn(move || match src {
            Source::Socket(path) => worker.run_socket(&path),
            Source::Replay(path) => worker.run_replay(&path),
        });
        if let Err(e) = spawned {
            shared.lock().unwrap().feed = Feed::Unavailable(format!("Cannot start the reader thread: {e}."));
        }
        Handle { shared, stop, source }
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn snapshot(&self) -> Snapshot {
        let s = self.shared.lock().unwrap();
        Snapshot { feed: s.feed.clone(), latest: s.history.back().cloned(), connections: s.connections, received: s.received, rejected: s.rejected, last_problem: s.last_problem.clone() }
    }

    #[allow(dead_code)] // read by the Trainer page, which is the next branch up
    /// The lines numbered `*cursor` and later, oldest first, and moves the cursor past them. A reader that
    /// fell more than `HISTORY_CAP` lines behind gets what is still kept.
    pub fn take_new(&self, cursor: &mut u64) -> Vec<PenLive> {
        let s = self.shared.lock().unwrap();
        let oldest = s.received - s.history.len() as u64;
        let from = (*cursor).clamp(oldest, s.received);
        let out = s.history.iter().skip((from - oldest) as usize).cloned().collect();
        *cursor = s.received;
        out
    }
}

struct Worker {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    wake: Box<dyn Fn() + Send>,
}

impl Worker {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn set_feed(&self, feed: Feed) {
        let changed = {
            let mut s = self.shared.lock().unwrap();
            let changed = s.feed != feed;
            if changed && matches!(feed, Feed::Live | Feed::Replay { done: false }) {
                s.connections += 1;
            }
            s.feed = feed;
            changed
        };
        if changed {
            (self.wake)();
        }
    }

    fn push_line(&self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        // Parse before taking the lock: the UI thread takes the same lock for its snapshots.
        let parsed = PenLive::from_line(line);
        {
            let mut s = self.shared.lock().unwrap();
            match parsed {
                Ok(p) => {
                    s.history.push_back(p);
                    if s.history.len() > HISTORY_CAP {
                        s.history.pop_front();
                    }
                    s.received += 1;
                }
                Err(e) => {
                    s.rejected += 1;
                    s.last_problem = Some(format!("A line from the feed was not understood: {e}"));
                }
            }
        }
        (self.wake)();
    }

    /// Sleep in short pieces so closing the app is not held up. False when the app is closing.
    fn sleep(&self, total: Duration) -> bool {
        let until = Instant::now() + total;
        while !self.stopping() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(WAKE));
        }
        false
    }

    fn run_socket(&self, path: &Path) {
        let mut attempt = 0;
        while !self.stopping() {
            match UnixStream::connect(path) {
                Ok(stream) => {
                    attempt = 0;
                    self.set_feed(Feed::Live);
                    let why = self.read_until_closed(stream);
                    self.set_feed(Feed::Unavailable(why));
                }
                Err(e) => self.set_feed(Feed::Unavailable(connect_reason(path, &e))),
            }
            if !self.sleep(backoff(attempt)) {
                return;
            }
            attempt += 1;
        }
    }

    /// Read lines until the other side closes or fails; returns why it ended.
    fn read_until_closed(&self, stream: UnixStream) -> String {
        // A timeout only so the thread notices the app closing; a quiet pen is not an error. Without it a
        // quiet socket would hold this thread for good, so a socket that refuses it is not used.
        if let Err(e) = stream.set_read_timeout(Some(WAKE)) {
            return format!("Cannot set a read timeout on the live feed: {e}. Trying again.");
        }
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            if self.stopping() {
                return "The app is closing.".into();
            }
            // Never read more than a line's worth at once: something that sends without ever ending a line
            // is not the feed, and must not grow `line` or keep this loop from checking `stopping`.
            let room = MAX_LINE.saturating_sub(line.len()) as u64;
            if room == 0 {
                return "The live feed sent a line that never ended. Trying again.".into();
            }
            match (&mut reader).take(room).read_line(&mut line) {
                Ok(0) => return "The pen service closed the live feed. Trying again.".into(),
                Ok(_) if line.ends_with('\n') => {
                    self.push_line(&line);
                    line.clear();
                }
                // A partial line before a timeout: keep it and read the rest.
                Ok(_) => {}
                // Whatever arrived before the timeout stays in `line`.
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return format!("Reading the live feed failed: {e}. Trying again."),
            }
        }
    }

    fn run_replay(&self, path: &Path) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => return self.set_feed(Feed::Unavailable(format!("Cannot read the recording {}: {e}.", path.display()))),
        };
        self.set_feed(Feed::Replay { done: false });
        let began = Instant::now();
        let mut first_t: Option<u64> = None;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            // Each line is sent when its own timestamp comes up, counted from the first line.
            if let Ok(p) = PenLive::from_line(line) {
                let due = Duration::from_millis(p.t_ms.saturating_sub(*first_t.get_or_insert(p.t_ms)));
                if !self.sleep(due.saturating_sub(began.elapsed())) {
                    return;
                }
            }
            self.push_line(line);
        }
        self.set_feed(Feed::Replay { done: true });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    /// A fresh directory for a socket. Unix socket paths are short (104 bytes on macOS), so not under TMPDIR.
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = PathBuf::from(format!("/tmp/facet-live-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn line(t_ms: u64, touching: bool) -> String {
        PenLive { t_ms, in_range: true, touching, mode: "ink".into(), ..Default::default() }.to_line()
    }

    #[test]
    fn the_source_comes_from_the_environment() {
        assert_eq!(source(env(&[])), Source::Socket("/run/facet/live.sock".into()));
        assert_eq!(source(env(&[("FACET_LIVE", "/tmp/x.sock")])), Source::Socket("/tmp/x.sock".into()));
        assert_eq!(source(env(&[("FACET_LIVE", "/tmp/x.sock"), ("FACET_LIVE_REPLAY", "r.jsonl")])), Source::Replay("r.jsonl".into()));
        assert_eq!(source(env(&[("FACET_LIVE", ""), ("FACET_LIVE_REPLAY", "")])), Source::Socket(DEFAULT_SOCKET.into()));
    }

    #[test]
    fn backoff_doubles_from_250_ms_to_4_s() {
        let ms: Vec<u128> = (0..7).map(|n| backoff(n).as_millis()).collect();
        assert_eq!(ms, [250, 500, 1000, 2000, 4000, 4000, 4000]);
        assert_eq!(backoff(u32::MAX), BACKOFF_MAX);
    }

    #[test]
    fn reasons_are_in_plain_words() {
        let p = Path::new("/run/facet/live.sock");
        let r = connect_reason(p, &std::io::Error::from(ErrorKind::NotFound));
        assert_eq!(r, "/run/facet/live.sock does not exist. The pen service is not running, or it is older than the live feed.");
        assert!(connect_reason(p, &std::io::Error::from(ErrorKind::ConnectionRefused)).starts_with("Nothing is listening on /run/facet/live.sock."));
        assert!(connect_reason(p, &std::io::Error::from(ErrorKind::PermissionDenied)).starts_with("No permission"));
    }

    #[test]
    fn a_missing_socket_is_reported_and_the_feed_starts_when_the_socket_appears() {
        let dir = temp_dir("appear");
        let path = dir.join("live.sock");
        let h = Handle::spawn(Source::Socket(path.clone()), || {});
        wait_for("unavailable", || matches!(h.snapshot().feed, Feed::Unavailable(_)));
        let Feed::Unavailable(why) = h.snapshot().feed else { unreachable!() };
        assert!(why.contains("does not exist"), "{why}");
        assert_eq!(h.snapshot().latest, None);

        // The service starts later: the worker's retry finds it.
        let listener = UnixListener::bind(&path).unwrap();
        let (mut conn, _) = listener.accept().unwrap();
        wait_for("live", || h.snapshot().feed == Feed::Live);
        conn.write_all(line(10, false).as_bytes()).unwrap();
        // one line split across two writes, then a line that is not PenLive, then a good one
        let l = line(20, true);
        conn.write_all(&l.as_bytes()[..9]).unwrap();
        conn.flush().unwrap();
        // longer than the read timeout, so the first half is held across a timed-out read
        std::thread::sleep(WAKE + Duration::from_millis(80));
        conn.write_all(&l.as_bytes()[9..]).unwrap();
        conn.write_all(b"{\"nonsense\":1}\n\n").unwrap();
        conn.write_all(line(30, false).as_bytes()).unwrap();
        wait_for("three lines", || h.snapshot().received == 3);
        let snap = h.snapshot();
        assert_eq!(snap.latest.as_ref().map(|p| (p.t_ms, p.touching)), Some((30, false)));
        assert_eq!(snap.rejected, 1);
        assert!(snap.last_problem.unwrap().contains("not understood"));

        let mut cursor = 0;
        let got: Vec<u64> = h.take_new(&mut cursor).iter().map(|p| p.t_ms).collect();
        assert_eq!((got, cursor), (vec![10, 20, 30], 3));
        assert!(h.take_new(&mut cursor).is_empty());

        // The service goes away: said so, and the last state is kept for the page.
        drop(conn);
        drop(listener);
        std::fs::remove_file(&path).unwrap();
        wait_for("closed", || matches!(h.snapshot().feed, Feed::Unavailable(_)));
        assert_eq!(h.snapshot().latest.map(|p| p.t_ms), Some(30));

        // ...and comes back: reconnects without being asked.
        let listener = UnixListener::bind(&path).unwrap();
        let (mut conn, _) = listener.accept().unwrap();
        conn.write_all(line(40, false).as_bytes()).unwrap();
        wait_for("line after reconnect", || h.snapshot().received == 4);
        assert_eq!(h.snapshot().feed, Feed::Live);
        assert_eq!(h.snapshot().connections, 2, "readers can tell the lines come from a second connection");
        assert_eq!(h.take_new(&mut cursor).iter().map(|p| p.t_ms).collect::<Vec<_>>(), [40]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_sender_that_never_ends_a_line_is_dropped_not_buffered() {
        let dir = temp_dir("endless");
        let path = dir.join("live.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let h = Handle::spawn(Source::Socket(path), || {});
        let (mut conn, _) = listener.accept().unwrap();
        // More than MAX_LINE bytes with no newline. The reader gives the connection up; writes then fail or
        // the reader reconnects, either way it says why.
        let junk = vec![b'x'; MAX_LINE + 4096];
        let _ = conn.write_all(&junk);
        wait_for("gave up on the endless line", || matches!(h.snapshot().feed, Feed::Unavailable(ref why) if why.contains("never ended")) || h.snapshot().connections >= 2);
        assert_eq!(h.snapshot().received, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_is_bounded_and_a_reader_that_fell_behind_gets_what_is_kept() {
        let dir = temp_dir("bounded");
        let path = dir.join("live.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let h = Handle::spawn(Source::Socket(path), || {});
        let (mut conn, _) = listener.accept().unwrap();
        let total = HISTORY_CAP as u64 + 500;
        let mut all = String::new();
        for t in 0..total {
            all.push_str(&line(t, false));
        }
        conn.write_all(all.as_bytes()).unwrap();
        wait_for("all lines", || h.snapshot().received == total);
        let mut cursor = 0;
        let got = h.take_new(&mut cursor);
        assert_eq!(got.len(), HISTORY_CAP);
        assert_eq!((got[0].t_ms, got.last().unwrap().t_ms, cursor), (500, total - 1, total));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_wake_callback_runs_when_something_changes() {
        let dir = temp_dir("wake");
        let path = dir.join("live.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let woke = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let w = woke.clone();
        let h = Handle::spawn(Source::Socket(path), move || {
            w.fetch_add(1, Ordering::Relaxed);
        });
        let (mut conn, _) = listener.accept().unwrap();
        conn.write_all(line(1, false).as_bytes()).unwrap();
        wait_for("a line", || h.snapshot().received == 1);
        assert!(woke.load(Ordering::Relaxed) >= 2, "once for Live, once for the line");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_replay_plays_lines_at_their_own_timestamps() {
        let dir = temp_dir("replay");
        let file = dir.join("r.jsonl");
        std::fs::write(&file, format!("{}\n{}{}", line(5000, false), line(5120, true), line(5240, false))).unwrap();
        let began = Instant::now();
        let h = Handle::spawn(Source::Replay(file), || {});
        // No upper bounds on time here: the test machine may be busy. The lower bound is the point.
        wait_for("replay done", || h.snapshot().feed == Feed::Replay { done: true });
        let took = began.elapsed();
        assert!(took >= Duration::from_millis(240), "the last line is 240 ms after the first: took {took:?}");
        let mut cursor = 0;
        assert_eq!(h.take_new(&mut cursor).iter().map(|p| p.t_ms).collect::<Vec<_>>(), [5000, 5120, 5240]);

        let missing = Handle::spawn(Source::Replay(dir.join("none.jsonl")), || {});
        wait_for("unreadable recording", || matches!(missing.snapshot().feed, Feed::Unavailable(_)));
        let Feed::Unavailable(why) = missing.snapshot().feed else { unreachable!() };
        assert!(why.starts_with("Cannot read the recording"), "{why}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
