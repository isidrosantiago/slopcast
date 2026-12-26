//! What the mod costs, for the log: once a minute the game's fps, its
//! slowest frame, and the time spent in the mod's own code.
//!
//! * Frames are the title's own count ([`GET_FRAME_COUNT`]), looked at from
//!   the script hook at most once a millisecond ([`tick`]).
//! * The mod's time is that of its two hooks that do work all the time: the
//!   script tick ([`SCRIPT`]) and the decoders' output step ([`AUDIO`]),
//!   without the title's own functions they call. The text hooks run on
//!   many threads and only look a label up, so those are counted, not timed.
//! * The lines are written by the mod's own thread ([`report`]), never from
//!   a hook.
//!
//! It cannot see what the mod makes the title do (more stations for traffic
//! to play, more logos in the menu): only a run without the mod shows that.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::addr::Addr;

/// The native's handler: its first result is the title's frame count. It
/// takes no argument and no lock.
const GET_FRAME_COUNT: Addr = Addr(0x3e8_5700);
const EVERY: Duration = Duration::from_secs(60);
/// How often the frame count is looked at, at most.
const LOOK_US: u64 = 1_000;
/// The title's count stands still at times while VODKA goes on drawing (for
/// 1.4 and 1.9 s in the first live test, with no frame over 113 ms in
/// VODKA's log), and in loading screens. From here a wait is a stop, told
/// apart from the frames: it may or may not have been a freeze.
const STOP_US: u64 = 500_000;
/// A slow frame, as VODKA's log counts its hitches.
const SLOW_US: u64 = 65_000;

/// Time spent in one of the mod's hooks, in ns.
pub struct Spent(AtomicU64);

pub static SCRIPT: Spent = Spent(AtomicU64::new(0));
pub static AUDIO: Spent = Spent(AtomicU64::new(0));
/// Labels looked up in the mod's texts.
pub static TEXTS: AtomicU64 = AtomicU64::new(0);

/// Adds the time it lived to its [`Spent`].
pub struct Timed(&'static Spent, Instant);

impl Spent {
    pub fn time(&'static self) -> Timed {
        Timed(self, Instant::now())
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        self.0.0.fetch_add(self.1.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// The frames seen since the last line.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
struct Sums {
    frames: u64,
    us: u64,
    slowest_us: u64,
    slow: u64,
    stops: u64,
}

struct Frames {
    /// The count seen last, and when it was first seen (µs).
    last: Option<(u32, u64)>,
    sums: Sums,
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames { last: None, sums: Sums { frames: 0, us: 0, slowest_us: 0, slow: 0, stops: 0 } });

impl Frames {
    fn look(&mut self, count: u32, at: u64) {
        let Some((before, since)) = self.last else {
            self.last = Some((count, at));
            return;
        };
        if count == before {
            return;
        }
        self.last = Some((count, at));
        let took = at.saturating_sub(since);
        // A count that went back (another session of the title) is no frames.
        if count < before {
            return;
        }
        if took >= STOP_US {
            self.sums.stops += 1;
            return;
        }
        let frames = u64::from(count - before);
        let each = took / frames;
        self.sums.frames += frames;
        self.sums.us += took;
        self.sums.slowest_us = self.sums.slowest_us.max(each);
        if each >= SLOW_US {
            self.sums.slow += frames;
        }
    }
}

/// On the script hook (a script thread, inside a native call).
pub fn tick(image: usize) {
    static START: OnceLock<Instant> = OnceLock::new();
    static NEXT_US: AtomicU64 = AtomicU64::new(0);
    static HANDLER: OnceLock<usize> = OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_micros() as u64;
    if now < NEXT_US.load(Ordering::Relaxed) {
        return;
    }
    NEXT_US.store(now + LOOK_US, Ordering::Relaxed);
    // Asked for once: a build without it is named once in the log.
    let handler = *HANDLER.get_or_init(|| image + GET_FRAME_COUNT);
    if handler == 0 {
        return;
    }
    // SAFETY: on the script thread inside a native call (hook.rs).
    let count = unsafe { crate::hook::call(handler, &[]) }[0] as u32;
    // Busy only while the line is written, once a minute.
    if let Ok(mut f) = FRAMES.try_lock() {
        f.look(count, now);
    }
}

/// What one line tells.
struct Minute {
    sums: Sums,
    seconds: f64,
    script_ns: u64,
    audio_ns: u64,
    texts: u64,
}

fn line(m: &Minute, shown: usize, on: Option<&str>) -> String {
    let ran = m.sums.frames > 0 && m.sums.us > 0;
    let fps = m.sums.frames as f64 * 1e6 / m.sums.us.max(1) as f64;
    // The hooks run in a pause too, which the frames leave out: their time
    // is that of the whole minute, per second, then per frame.
    let (per, each) = if ran { (m.seconds * fps, "frame") } else { (m.seconds, "second") };
    let ms = |ns: u64| ns as f64 / 1e6 / per;
    let frames = if ran {
        let (over, slowest) = (m.sums.us as f64 / 1e6, m.sums.slowest_us as f64 / 1e3);
        format!("{fps:.1} fps over {over:.0} s, slowest frame {slowest:.0} ms, {} of {} ms or more, {} stop(s)", m.sums.slow, SLOW_US / 1000, m.sums.stops)
    } else {
        "no frames counted (paused or loading)".to_owned()
    };
    let radio = on.map_or_else(|| "none of them on".to_owned(), |name| format!("{name:?} on"));
    format!(
        "{frames}; Slopcast {:.3} ms a {each} (script {:.3}, audio {:.3}), {:.0} texts looked up a second; {shown} station(s) shown, {radio}",
        ms(m.script_ns + m.audio_ns),
        ms(m.script_ns),
        ms(m.audio_ns),
        m.texts as f64 / m.seconds
    )
}

/// Writes the lines, for as long as the game runs. On the mod's own thread.
pub fn report() {
    let mut mods = crate::about::mods();
    tracing::info!("mods: {mods}");
    let (mut faults, mut first, mut idle) = (crate::addr::faults(), true, false);
    let (mut since, mut script, mut audio, mut texts) = (Instant::now(), 0, 0, 0);
    loop {
        std::thread::sleep(EVERY);
        // Some loaders load their mods after the game has begun.
        let mods_now = crate::about::mods();
        if mods_now != mods {
            tracing::info!("mods: {mods_now}");
            mods = mods_now;
        }
        // The addresses: once all are in use, then only when one failed.
        let faults_now = crate::addr::faults();
        if first || faults_now != faults {
            tracing::info!("addr: {}", crate::addr::summary());
            (first, faults) = (false, faults_now);
        }
        let sums = std::mem::take(&mut FRAMES.lock().unwrap_or_else(|e| e.into_inner()).sums);
        let now = (SCRIPT.0.load(Ordering::Relaxed), AUDIO.0.load(Ordering::Relaxed), TEXTS.load(Ordering::Relaxed));
        let minute = Minute { sums, seconds: since.elapsed().as_secs_f64(), script_ns: now.0 - script, audio_ns: now.1 - audio, texts: now.2 - texts };
        (since, script, audio, texts) = (Instant::now(), now.0, now.1, now.2);
        // A long pause is said once.
        if sums.frames == 0 && idle {
            continue;
        }
        idle = sums.frames == 0;
        tracing::info!("perf: {}", line(&minute, crate::radioslot::shown(), crate::radioengine::station_on()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames() -> Frames {
        Frames { last: None, sums: Sums::default() }
    }

    #[test]
    fn frames_are_counted_once_however_often_the_hook_looks() {
        let mut f = frames();
        // 25 ms a frame, looked at five times in each.
        for i in 0..=40u64 {
            for k in 0..5 {
                f.look(100 + i as u32, i * 25_000 + k * 1_000);
            }
        }
        assert_eq!(f.sums, Sums { frames: 40, us: 1_000_000, slowest_us: 25_000, slow: 0, stops: 0 });
    }

    #[test]
    fn a_slow_frame_counts_and_a_stop_does_not() {
        let mut f = frames();
        f.look(1, 0);
        f.look(2, 80_000);
        // A loading screen, then the title's count from the start again.
        f.look(3, 580_000);
        f.look(4, 9_000_000);
        f.look(1, 9_020_000);
        f.look(2, 9_040_000);
        // Frames that ran between two looks (a menu without scripts).
        f.look(12, 9_240_000);
        assert_eq!(f.sums, Sums { frames: 12, us: 300_000, slowest_us: 80_000, slow: 1, stops: 2 });
    }

    #[test]
    fn the_line_says_what_the_mod_costs() {
        let sums = Sums { frames: 2280, us: 57_000_000, slowest_us: 85_400, slow: 3, stops: 1 };
        let m = Minute { sums, seconds: 60.0, script_ns: 30_000_000, audio_ns: 6_000_000, texts: 120_000 };
        assert_eq!(
            line(&m, 3, Some("Xkalibvr")),
            "40.0 fps over 57 s, slowest frame 85 ms, 3 of 65 ms or more, 1 stop(s); Slopcast 0.015 ms a frame (script 0.013, audio 0.003), 2000 texts looked up a second; 3 station(s) shown, \"Xkalibvr\" on"
        );
        let paused = line(&Minute { sums: Sums::default(), ..m }, 0, None);
        assert!(paused.starts_with("no frames counted") && paused.contains("0.600 ms a second") && paused.ends_with("0 station(s) shown, none of them on"), "{paused}");
    }

    #[test]
    fn a_hook_s_time_is_added_when_it_ends() {
        static HOOK: Spent = Spent(AtomicU64::new(0));
        let timed = HOOK.time();
        std::thread::sleep(Duration::from_millis(5));
        drop(timed);
        assert!(HOOK.0.load(Ordering::Relaxed) >= 5_000_000);
    }
}
