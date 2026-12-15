//! The Trainer's gesture clips: WebP frames with alpha, embedded in the binary (see build.rs), decoded on a
//! worker thread. Only the clip that is showing is decoded; dropping its `Player` stops the worker and frees
//! the frames. The UI thread never decodes: it takes finished frames from a channel.

use eframe::egui::{self, ColorImage};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/clips.rs"));

pub const FPS: u32 = 24;
/// Every clip is rendered at this size; the page keeps this shape.
pub const SIZE: [f32; 2] = [720.0, 405.0];

/// The embedded frames of a clip, in order. None when the clip was not rendered into this build.
pub fn frames(name: &str) -> Option<&'static [&'static [u8]]> {
    CLIPS.iter().find(|(n, _)| *n == name).map(|(_, f)| *f)
}

/// Which frame shows `elapsed_ms` after the clip started: 24 a second, round and round.
pub fn frame_at(elapsed_ms: u64, total: usize) -> usize {
    if total == 0 {
        return 0;
    }
    ((elapsed_ms * FPS as u64 / 1000) % total as u64) as usize
}

/// Decode one WebP frame to the premultiplied RGBA egui draws.
pub fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP).map_err(|e| e.to_string())?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// How long decoding took, per frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DecodeStats {
    pub frames: usize,
    pub total: Duration,
    pub slowest: Duration,
}

impl DecodeStats {
    pub fn add(&mut self, took: Duration) {
        self.frames += 1;
        self.total += took;
        self.slowest = self.slowest.max(took);
    }
    pub fn mean_ms(&self) -> f64 {
        if self.frames == 0 {
            0.0
        } else {
            self.total.as_secs_f64() * 1000.0 / self.frames as f64
        }
    }
    pub fn line(&self) -> String {
        format!("{} frames decoded, {:.1} ms each on average, slowest {:.1} ms", self.frames, self.mean_ms(), self.slowest.as_secs_f64() * 1000.0)
    }
}

/// Decode every frame of every embedded clip on this thread and report the time (`facet --clip-stats`).
pub fn stats_report() -> String {
    let mut out = String::new();
    let mut all = DecodeStats::default();
    for (name, frames) in CLIPS {
        let mut stats = DecodeStats::default();
        let bytes: usize = frames.iter().map(|f| f.len()).sum();
        for f in *frames {
            let began = Instant::now();
            let ok = decode(f).is_ok();
            let took = began.elapsed();
            if ok {
                stats.add(took);
                all.add(took);
            }
        }
        out.push_str(&format!("{name}: {} frames, {} kB; {}\n", frames.len(), bytes / 1000, stats.line()));
    }
    out.push_str(&format!("all clips: {}; one frame every {:.1} ms at {FPS} fps\n", all.line(), 1000.0 / FPS as f64));
    out
}

enum Decoded {
    Frame(Arc<ColorImage>, Duration),
    Failed(String),
}

pub struct Player {
    name: String,
    total: usize,
    rx: Option<Receiver<Decoded>>,
    cancel: Arc<AtomicBool>,
    frames: Vec<Arc<ColorImage>>,
    texture: Option<egui::TextureHandle>,
    /// The frame the texture holds.
    shown: Option<usize>,
    began: Instant,
    /// Screenshots: show this frame instead of following the clock.
    pinned: Option<usize>,
    pub stats: DecodeStats,
    pub problem: Option<String>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Player {
    /// Start decoding `name` on a worker thread. `wake` is called as frames become ready.
    pub fn start(name: &str, pinned: Option<usize>, wake: impl Fn() + Send + 'static) -> Player {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut player = Player {
            name: name.to_string(),
            total: 0,
            rx: None,
            cancel: cancel.clone(),
            frames: Vec::new(),
            texture: None,
            shown: None,
            began: Instant::now(),
            pinned,
            stats: DecodeStats::default(),
            problem: None,
        };
        let Some(source) = frames(name) else {
            player.problem = Some(format!("The clip \"{name}\" is not in this build."));
            return player;
        };
        player.total = source.len();
        let (tx, rx) = mpsc::channel();
        player.rx = Some(rx);
        let spawned = std::thread::Builder::new().name("facet-clip".into()).spawn(move || {
            for bytes in source {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let began = Instant::now();
                let msg = match decode(bytes) {
                    Ok(img) => Decoded::Frame(Arc::new(img), began.elapsed()),
                    Err(e) => Decoded::Failed(e),
                };
                let failed = matches!(msg, Decoded::Failed(_));
                if tx.send(msg).is_err() || failed {
                    return;
                }
                wake();
            }
        });
        if let Err(e) = spawned {
            player.problem = Some(format!("Cannot start the clip decoder: {e}."));
        }
        player
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn loaded(&self) -> bool {
        self.total > 0 && self.frames.len() == self.total
    }

    /// Take what the worker has finished, pick the frame for now and return its texture.
    /// Cheap: no decoding here, and the texture is only replaced when the frame changes.
    pub fn texture(&mut self, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        if let Some(rx) = &self.rx {
            let was_empty = self.frames.is_empty();
            for msg in rx.try_iter() {
                match msg {
                    Decoded::Frame(img, took) => {
                        self.frames.push(img);
                        self.stats.add(took);
                    }
                    Decoded::Failed(e) => self.problem = Some(format!("A frame of \"{}\" could not be decoded: {e}.", self.name)),
                }
            }
            if was_empty && !self.frames.is_empty() {
                // The clip starts when its first frame is ready, not when it was asked for.
                self.began = Instant::now();
            }
        }
        if self.frames.is_empty() {
            return None;
        }
        // Until every frame is decoded, hold on the newest one that is.
        let want = self.pinned.unwrap_or_else(|| frame_at(self.began.elapsed().as_millis() as u64, self.total));
        let frame = want.min(self.frames.len() - 1);
        if self.shown != Some(frame) {
            let image = egui::ImageData::Color(self.frames[frame].clone());
            match &mut self.texture {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => self.texture = Some(ctx.load_texture("trainer-clip", image, egui::TextureOptions::LINEAR)),
            }
            self.shown = Some(frame);
        }
        self.texture.as_ref()
    }

    /// When the next frame is due, for `request_repaint_after`.
    pub fn next_frame_in(&self) -> Duration {
        // Nothing moves: a held frame, or a clip that is missing or failed. Decoded frames wake the UI themselves.
        if (self.pinned.is_some() && self.loaded()) || self.frames.is_empty() {
            return Duration::from_secs(1);
        }
        let period = 1_000_000 / FPS as u128;
        Duration::from_micros((period - self.began.elapsed().as_micros() % period) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trainer::Step;

    #[test]
    fn frames_follow_the_clock_and_loop() {
        assert_eq!(frame_at(0, 60), 0);
        assert_eq!(frame_at(41, 60), 0);
        assert_eq!(frame_at(42, 60), 1);
        assert_eq!(frame_at(1000, 60), 24);
        assert_eq!(frame_at(2499, 60), 59);
        assert_eq!(frame_at(2500, 60), 0, "a 60-frame clip is 2.5 s long");
        assert_eq!(frame_at(123_456, 0), 0);
    }

    #[test]
    fn every_step_has_an_embedded_clip_of_the_right_size_that_loops() {
        let mut bytes = 0;
        for step in Step::ALL {
            let f = frames(step.clip()).unwrap_or_else(|| panic!("no clip for {}", step.key()));
            assert!(f.len() >= 48, "{}: {} frames", step.key(), f.len());
            bytes += f.iter().map(|b| b.len()).sum::<usize>();
            let first = decode(f[0]).unwrap();
            assert_eq!(first.size, [SIZE[0] as usize, SIZE[1] as usize], "{}", step.key());
            // Transparent background: the top-left corner is clear, and something is drawn.
            assert_eq!(first.pixels[0].a(), 0, "{}", step.key());
            assert!(first.pixels.iter().any(|p| p.a() == 255), "{}", step.key());
            // Loopable: the last frame is one step from the first, so nearly every pixel matches.
            let last = decode(f[f.len() - 1]).unwrap();
            let differing = first.pixels.iter().zip(&last.pixels).filter(|(a, b)| a.r().abs_diff(b.r()) > 24 || a.a().abs_diff(b.a()) > 24).count();
            assert!(differing * 100 < first.pixels.len(), "{}: {differing} pixels differ between the last and first frame", step.key());
        }
        let mut used: Vec<&str> = Step::ALL.iter().map(|s| s.clip()).collect();
        used.sort();
        used.dedup();
        assert_eq!(CLIPS.iter().map(|c| c.0).collect::<Vec<_>>(), used, "no clip without a step, no step without a clip");
        assert!(bytes <= 25_000_000, "the clips are {bytes} bytes; the budget is 25 MB");
    }

    #[test]
    fn a_missing_clip_is_a_problem_in_words_not_a_panic() {
        let p = Player::start("no-such-clip", None, || {});
        assert_eq!(p.problem.as_deref(), Some("The clip \"no-such-clip\" is not in this build."));
        assert!(!p.loaded());
    }

    #[test]
    fn decode_stats_average() {
        let mut s = DecodeStats::default();
        assert_eq!(s.mean_ms(), 0.0);
        s.add(Duration::from_millis(2));
        s.add(Duration::from_millis(6));
        assert_eq!((s.frames, s.mean_ms(), s.slowest), (2, 4.0, Duration::from_millis(6)));
        assert_eq!(s.line(), "2 frames decoded, 4.0 ms each on average, slowest 6.0 ms");
    }
}
