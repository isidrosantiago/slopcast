//! A level meter for the radio (`SLOPCAST_METER=1`): how loud the game's
//! own stations are next to ours, measured at the same point for both:
//! each radio decoder's 20 ms right before the game reads it out (ours
//! after they were written into our stations' decoders), so before the
//! game's volume sliders, ducking and effects.
//!
//! * Loudness is ITU-R BS.1770 (K-weighted, in LUFS): short-term (the last
//!   3 s) and integrated (gated: -70 LUFS absolute, -10 LU relative) per
//!   station over the session, so silence and pauses do not count.
//! * Peaks are sample peaks in dBFS (a sample of 1.0 is 0 dBFS), with
//!   counts of samples at or over 0 dBFS and over -1 dBFS.
//! * A station's decoders (the current track's sounds) are summed by
//!   energy; a mono decoder counts as dual mono.
//!
//! The engine's tick publishes every station's current decoders
//! ([`publish`]), the decoder hook measures them ([`measure`]), and every
//! 10 s [`report`] gives one line per station that played.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use radiopack::loudness::{Biquad, integrated, k_weighting, lufs};

/// Whether the meter is on (`SLOPCAST_METER=1`).
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("SLOPCAST_METER").as_deref() == Ok("1"))
}

const SLOTS: usize = 64;
/// The metered decoders, and for each its station's id (low 32 bits) and
/// whether it is the station's first decoder (bit 32), whose frames count
/// the station's time.
static DECODER: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static META: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

/// From the engine's tick: (decoder, station id, first of its station).
pub fn publish(list: &[(usize, u32, bool)]) {
    for (i, (d, m)) in DECODER.iter().zip(&META).enumerate() {
        let (dec, id, first) = list.get(i).copied().unwrap_or((0, 0, false));
        // The station first, so a decoder is never counted for another.
        m.store(u64::from(id) | (u64::from(first) << 32), Ordering::Relaxed);
        d.store(dec, Ordering::Relaxed);
    }
}

/// 100 ms at 48 kHz: the step of the 400 ms blocks (75% overlap).
const SUB_FRAMES: u64 = 4800;

#[derive(Default)]
struct Station {
    /// The 100 ms being summed: K-weighted energy (summed over channels)
    /// and frames.
    sub_energy: f64,
    sub_frames: u64,
    /// The last 30 sub-blocks' mean squares (3 s: short-term).
    subs: VecDeque<f64>,
    /// Every 400 ms block's mean square, one per 100 ms (integrated).
    blocks: Vec<f64>,
    /// Since the last report.
    window_peak: f32,
    window_short_max: f64,
    window_frames: u64,
    /// The session.
    peak: f32,
    clipped: u64,
    over_1db: u64,
    samples: u64,
}

#[derive(Default)]
struct State {
    filters: HashMap<usize, [[Biquad; 2]; 2]>,
    stations: HashMap<u32, Station>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn dbfs(peak: f32) -> f64 {
    if peak > 0.0 { 20.0 * f64::from(peak).log10() } else { f64::NEG_INFINITY }
}

/// From the decoder hook, on the game's audio thread: the decoder's 20 ms
/// as the game is about to read it (interleaved, `channels` of 1 or 2).
pub fn measure(decoder: usize, samples: &[f32], channels: usize) {
    let Some(slot) = DECODER.iter().position(|d| decoder != 0 && d.load(Ordering::Relaxed) == decoder) else { return };
    let meta = META[slot].load(Ordering::Relaxed);
    let (id, first) = (meta as u32, meta >> 32 & 1 == 1);
    // Never wait on the audio thread: a step missed while the report reads
    // the totals is not counted.
    let Ok(mut guard) = STATE.try_lock() else { return };
    let state = guard.get_or_insert_with(State::default);
    let filters = state.filters.entry(decoder).or_insert_with(|| [k_weighting(48_000), k_weighting(48_000)]);
    let mut energy = 0.0;
    let (mut peak, mut clipped, mut over) = (0.0f32, 0, 0);
    for frame in samples.chunks_exact(channels) {
        for (c, &x) in frame.iter().enumerate() {
            let a = x.abs();
            peak = peak.max(a);
            clipped += u64::from(a >= 1.0);
            over += u64::from(a > 0.891_250_9);
            let [s1, s2] = &mut filters[c];
            let y = s2.run(s1.run(f64::from(x)));
            energy += y * y * if channels == 1 { 2.0 } else { 1.0 };
        }
    }
    let s = state.stations.entry(id).or_default();
    s.sub_energy += energy;
    s.window_peak = s.window_peak.max(peak);
    s.peak = s.peak.max(peak);
    s.clipped += clipped;
    s.over_1db += over;
    s.samples += samples.len() as u64;
    if !first {
        return;
    }
    let frames = (samples.len() / channels) as u64;
    s.sub_frames += frames;
    s.window_frames += frames;
    if s.sub_frames < SUB_FRAMES {
        return;
    }
    let mean = s.sub_energy / s.sub_frames as f64;
    (s.sub_energy, s.sub_frames) = (0.0, 0);
    if s.subs.len() == 30 {
        s.subs.pop_front();
    }
    s.subs.push_back(mean);
    if s.subs.len() >= 4 {
        s.blocks.push(s.subs.iter().rev().take(4).sum::<f64>() / 4.0);
    }
    if s.subs.len() == 30 {
        let short = s.subs.iter().sum::<f64>() / 30.0;
        s.window_short_max = s.window_short_max.max(short);
    }
}

/// One line per station that played since the last report.
pub fn report() -> Vec<String> {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(state) = guard.as_mut() else { return Vec::new() };
    let ours = crate::radio::stations();
    let mut lines = Vec::new();
    let mut ids: Vec<u32> = state.stations.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let s = state.stations.get_mut(&id).expect("listed above");
        if s.window_frames == 0 || s.window_peak == 0.0 {
            s.window_frames = 0;
            continue;
        }
        let name = match ours.iter().find(|o| o.object == id) {
            Some(o) => format!("{:?} (ours, station volume {:.2})", o.name, o.volume),
            None => format!("{id:08x} (game)"),
        };
        let short = s.subs.iter().sum::<f64>() / s.subs.len().max(1) as f64;
        let whole = match integrated(&s.blocks) {
            Some((l, n)) => format!("integrated {l:.1} LUFS over {:.1} min", n as f64 / 600.0),
            None => "integrated: not enough yet".to_owned(),
        };
        let max = if s.window_short_max > 0.0 { format!(", max {:.1}", lufs(s.window_short_max)) } else { String::new() };
        lines.push(format!(
            "meter: {name}: short-term {:.1} LUFS{max} in the last 10 s; {whole}; peak {:.1} dBFS (10 s), {:.1} dBFS (session); {} samples at or over 0 dBFS, {} over -1 dBFS, of {}",
            lufs(short),
            dbfs(s.window_peak),
            dbfs(s.peak),
            s.clipped,
            s.over_1db,
            s.samples,
        ));
        s.window_peak = 0.0;
        s.window_short_max = 0.0;
        s.window_frames = 0;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BS.1770: a 0 dBFS 997 Hz sine in both channels reads about -0.0 LUFS
    /// (left and right each -3.01 LUFS).
    #[test]
    fn a_full_scale_sine_in_both_channels_is_about_0_lufs() {
        let mut f = [k_weighting(48_000), k_weighting(48_000)];
        let (mut e, mut n) = (0.0, 0u64);
        for i in 0..48_000 * 3 {
            let x = (std::f64::consts::TAU * 997.0 * f64::from(i) / 48_000.0).sin();
            for c in &mut f {
                let [s1, s2] = c;
                let y = s2.run(s1.run(x));
                if i >= 48_000 {
                    e += y * y;
                }
            }
            n += u64::from(i >= 48_000);
        }
        let l = lufs(e / n as f64);
        assert!((l - 0.0).abs() < 0.1, "{l}");
    }

    #[test]
    fn silence_is_gated_out() {
        let mut blocks = vec![0.0; 100];
        assert!(integrated(&blocks).is_none());
        blocks.extend(std::iter::repeat_n(0.01, 100));
        let (l, n) = integrated(&blocks).expect("loud blocks");
        assert_eq!(n, 100);
        assert!((l - lufs(0.01)).abs() < 1e-9);
    }
}
