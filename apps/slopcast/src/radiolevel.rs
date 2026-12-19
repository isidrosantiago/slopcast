//! Our stations' level, next to the game's: each song is brought to about
//! the loudness of the game's own stations, then a limiter keeps the
//! peaks that gain pushes up under the ceiling.
//!
//! Measured with the level meter (radiometer.rs, `SLOPCAST_METER=1`), at
//! the decoders, before the game's volume and effects: the game's stations
//! sit at -10.6 to -15.1 LUFS (about -12.5 in the middle) with peaks up to
//! about -0.2 dBFS; ours, at the station volume 0.8, at -16.9 LUFS with
//! peaks at -1.9 dBFS. Turning ours up by the 4 to 5 dB missing would take
//! their peaks over full scale, hence the limiter.
//!
//! * [`song_gain`]: once per song, when it is opened: its integrated
//!   loudness (BS.1770, gated; the pack's `lufs`, which Studio measures
//!   when it saves, else measured here: [`song_loudness`]) and the gain that takes it to
//!   [`TARGET_LUFS`], within +-[`MAX_GAIN_DB`]. The station's volume applies
//!   on top, relative to the packs' default 0.8 (so 0.8 is the game's
//!   level).
//! * [`Limiter`]: on the feeder's 48 kHz stereo, both channels linked:
//!   5 ms lookahead, so the gain is down before a peak arrives and no
//!   sample passes the ceiling ([`CEILING_DB`]); 120 ms release.
//!
//! `SLOPCAST_LEVEL=0` turns both off (the songs as they are, times the
//! station's volume, as before).

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// The loudness songs are brought to: about the middle of the game's
/// stations.
pub(crate) const TARGET_LUFS: f64 = -12.5;
/// At most this much gain up or down per song.
const MAX_GAIN_DB: f64 = 12.0;
/// The limiter's ceiling.
const CEILING_DB: f32 = -1.0;
/// The packs' default station volume: the game's level.
pub(crate) const DEFAULT_VOLUME: f32 = 0.8;
/// The limiter's lookahead and release at 48 kHz.
const LOOKAHEAD: usize = 240;
const RELEASE_SECONDS: f64 = 0.12;

/// Whether the level stage is on (not `SLOPCAST_LEVEL=0`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("SLOPCAST_LEVEL").as_deref() != Ok("0"))
}

/// The tracks' loudness the mod measured itself (packs saved before
/// Studio measured them, the legacy station), by file.
static MEASURED: Mutex<Option<HashMap<PathBuf, Option<f64>>>> = Mutex::new(None);

/// A track's integrated loudness in LUFS (None: silent) and where it came
/// from: the pack's `lufs`, else measured here (once per file, read a
/// second at a time; [`measure_missing`] does it ahead).
pub(crate) fn song_loudness(track: &crate::radio::TrackInfo) -> (Option<f64>, &'static str) {
    if let Some(l) = track.lufs {
        return (Some(l), "from the pack");
    }
    if let Some(known) = MEASURED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&track.path).copied()) {
        return (known, "measured");
    }
    let l = match radiopack::loudness::measure_file(&track.path) {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("radio level: {}: {e}", track.path.display());
            None
        }
    };
    MEASURED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(track.path.clone(), l);
    (l, "measured now")
}

/// Measures, on a thread of its own, every track whose pack gave no
/// loudness, so tuning in never waits on it.
pub(crate) fn measure_missing() {
    if !on() {
        return;
    }
    let missing: Vec<&'static crate::radio::TrackInfo> = crate::radio::stations().iter().flat_map(|s| &s.tracks).filter(|t| t.lufs.is_none()).collect();
    if missing.is_empty() {
        return;
    }
    tracing::info!("radio level: {} track(s) have no loudness in their pack (save the station in Studio once to add it); measuring them", missing.len());
    let _ = std::thread::Builder::new().name("slopcast radio level".into()).spawn(move || {
        let started = std::time::Instant::now();
        for t in &missing {
            let _ = song_loudness(t);
        }
        tracing::info!("radio level: {} track(s) measured in {} ms", missing.len(), started.elapsed().as_millis());
    });
}

/// The linear gain that takes a song of `loudness` LUFS to the target.
pub(crate) fn song_gain(loudness: Option<f64>) -> f32 {
    let Some(l) = loudness else { return 1.0 };
    10f64.powf((TARGET_LUFS - l).clamp(-MAX_GAIN_DB, MAX_GAIN_DB) / 20.0) as f32
}

/// A lookahead peak limiter for interleaved stereo, channels linked.
///
/// For each frame the gain it needs (`ceiling / peak`, at most 1) goes
/// through a release (the gain falls at once, rises back over the release)
/// and the minimum over the lookahead, then a moving average over the
/// lookahead; the audio is delayed by the lookahead. Every gain averaged
/// for a frame is at most that frame's own need, so it never passes the
/// ceiling, and the gain ramps down over the lookahead instead of jumping.
pub(crate) struct Limiter {
    ceiling: f32,
    release: f64,
    /// The gain after the release.
    env: f64,
    /// (frame number, gain) with gains rising from the front: the window's
    /// minimum at the front.
    window: VecDeque<(u64, f64)>,
    /// The last lookahead minimums and their sum.
    held: VecDeque<f64>,
    held_sum: f64,
    delay: VecDeque<[f32; 2]>,
    n: u64,
}

impl Limiter {
    pub(crate) fn new() -> Self {
        Self {
            ceiling: 10f32.powf(CEILING_DB / 20.0),
            release: 1.0 - (-1.0 / (RELEASE_SECONDS * 48_000.0)).exp(),
            env: 1.0,
            window: VecDeque::with_capacity(LOOKAHEAD + 1),
            held: VecDeque::from(vec![1.0; LOOKAHEAD]),
            held_sum: LOOKAHEAD as f64,
            delay: VecDeque::from(vec![[0.0; 2]; LOOKAHEAD - 1]),
            n: 0,
        }
    }

    /// One frame in, the frame from the lookahead ago out, limited.
    pub(crate) fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let need = if peak > self.ceiling { f64::from(self.ceiling / peak) } else { 1.0 };
        self.env = if need < self.env { need } else { self.env + (need - self.env) * self.release };
        // The minimum of the last LOOKAHEAD gains.
        while self.window.back().is_some_and(|&(_, g)| g >= self.env) {
            self.window.pop_back();
        }
        self.window.push_back((self.n, self.env));
        while self.window.front().is_some_and(|&(i, _)| i + LOOKAHEAD as u64 <= self.n) {
            self.window.pop_front();
        }
        self.n += 1;
        let min = self.window.front().map_or(1.0, |&(_, g)| g);
        // Their average over the last LOOKAHEAD minimums.
        self.held_sum += min - self.held.pop_front().unwrap_or(1.0);
        self.held.push_back(min);
        // Kept exact: the running sum drifts over hours otherwise.
        if self.n.is_multiple_of(48_000) {
            self.held_sum = self.held.iter().sum();
        }
        let gain = (self.held_sum / LOOKAHEAD as f64).min(1.0) as f32;
        self.delay.push_back([l, r]);
        let [dl, dr] = self.delay.pop_front().unwrap_or([0.0; 2]);
        (dl * gain, dr * gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, amplitude: f64, seconds: f64, rate: u32) -> Vec<[f32; 2]> {
        (0..(seconds * f64::from(rate)) as usize)
            .map(|i| {
                let v = (amplitude * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin()) as f32;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn the_gain_takes_a_song_to_the_target_within_the_limit() {
        assert!((song_gain(Some(-18.5)) - 10f32.powf(6.0 / 20.0)).abs() < 1e-4);
        assert!((song_gain(Some(-40.0)) - 10f32.powf(12.0 / 20.0)).abs() < 1e-4);
        assert_eq!(song_gain(None), 1.0);
    }

    #[test]
    fn no_sample_passes_the_ceiling_and_quiet_audio_is_untouched() {
        let ceiling = 10f32.powf(CEILING_DB / 20.0);
        let mut lim = Limiter::new();
        // Loud, with sudden peaks: a sine at +6 dBFS with single-sample spikes.
        let mut out = Vec::new();
        for (i, f) in sine(110.0, 2.0, 2.0, 48_000).into_iter().enumerate() {
            let x = if i % 5000 == 0 { 4.0 } else { f[0] };
            out.push(lim.run(x, -x));
        }
        let max = out.iter().map(|&(l, r)| l.abs().max(r.abs())).fold(0.0f32, f32::max);
        assert!(max <= ceiling + 1e-6, "{max}");
        // Quiet: passes unchanged, only delayed.
        let mut lim = Limiter::new();
        let input = sine(440.0, 0.5, 0.5, 48_000);
        let out: Vec<(f32, f32)> = input.iter().map(|f| lim.run(f[0], f[1])).collect();
        for i in LOOKAHEAD..input.len() {
            assert!((out[i].0 - input[i + 1 - LOOKAHEAD][0]).abs() < 1e-6);
        }
    }
}
