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

/// One biquad, transposed direct form II.
#[derive(Clone, Copy)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    pub(crate) fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// BS.1770's K-weighting at `rate`: the head's shelf, then the high-pass
/// (the standard's two filters from their analog prototypes, as
/// libebur128 makes them; at 48 kHz they are the standard's coefficients).
pub(crate) fn k_weighting(rate: u32) -> [Biquad; 2] {
    let rate = f64::from(rate.max(8000));
    let (f0, gain_db, q) = (1_681.974_450_955_533, 3.999_843_853_973_347, 0.707_175_236_955_419_6);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let vh = 10f64.powf(gain_db / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let high_pass = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], z: [0.0; 2] };
    [shelf, high_pass]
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

pub(crate) fn lufs(mean_square: f64) -> f64 {
    if mean_square > 0.0 { -0.691 + 10.0 * mean_square.log10() } else { f64::NEG_INFINITY }
}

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

/// The gated loudness of a station's blocks (BS.1770-4).
pub(crate) fn integrated(blocks: &[f64]) -> Option<(f64, usize)> {
    let absolute = 10f64.powf((-70.0 + 0.691) / 10.0);
    let loud: Vec<f64> = blocks.iter().copied().filter(|&b| b > absolute).collect();
    if loud.is_empty() {
        return None;
    }
    let relative = loud.iter().sum::<f64>() / loud.len() as f64 / 10.0;
    let kept: Vec<f64> = loud.into_iter().filter(|&b| b > relative).collect();
    (!kept.is_empty()).then(|| (lufs(kept.iter().sum::<f64>() / kept.len() as f64), kept.len()))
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
    fn the_filters_at_48_khz_are_the_standards() {
        let [shelf, high_pass] = k_weighting(48_000);
        let want = [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85, -1.690_659_293_182_41, 0.732_480_774_215_85];
        let got = [shelf.b[0], shelf.b[1], shelf.b[2], shelf.a[0], shelf.a[1]];
        assert!(want.iter().zip(got).all(|(w, g)| (w - g).abs() < 1e-9), "{got:?}");
        assert!((high_pass.a[0] + 1.990_047_454_833_98).abs() < 1e-9 && (high_pass.a[1] - 0.990_072_250_366_21).abs() < 1e-9);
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
