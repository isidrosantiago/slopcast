//! Our stations' bookkeeping (the game's own audio engine plays them:
//! radioengine.rs; the separate WASAPI player of runs 13-25 is gone).
//!
//! * Playlists: each station's tracks (a pack's, in its play order; the
//!   legacy station's `.wav` files in name order) that read, with their
//!   lengths; 16- or 24-bit PCM or 32-bit float WAV, mono or stereo, any
//!   rate (`radiopack::wav`).
//! * Live: a station's position is the wall clock's seconds modulo its
//!   playlist's length ([`live_position`]), so tuning in lands mid-song.
//! * Which is ours: the title's "current station" native
//!   (0x383462bd52ad0e50, radioargs.rs run 6: its first result is the
//!   current station's id) is detoured; it notes the station and, when it
//!   is one of ours, the car's script handle ([`now_on`], for the menu's
//!   song text).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

/// The current-station native's handler (resolved by its id,
/// 0x383462bd52ad0e50: RADIO_CURRENT_STATION).
pub(crate) const CURRENT_STATION: crate::addr::Addr = crate::addr::Addr(0x4bf_40d0);
/// How recently the native must have named our station for us to play.
const RECENT_MS: u64 = 400;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CURRENT: AtomicU32 = AtomicU32::new(0);
static SEEN_MS: AtomicU64 = AtomicU64::new(0);
/// The script handle (first argument cell) the native was last asked with
/// while it named one of our stations: the player's car.
static OURS_HANDLE: AtomicU64 = AtomicU64::new(0);
/// Each station's playlist as played: (index into its tracks, seconds).
static LISTS: std::sync::OnceLock<Vec<Vec<(usize, f64)>>> = std::sync::OnceLock::new();

/// A station's playlist as played: (index into its tracks, seconds).
pub(crate) fn playlist_of(station: usize) -> Option<&'static [(usize, f64)]> {
    LISTS.get()?.get(station).map(Vec::as_slice).filter(|l| !l.is_empty())
}

/// The car handle our station was last named for (research log).
pub(crate) fn ours_handle() -> u64 {
    OURS_HANDLE.load(Ordering::Relaxed)
}

/// Which of our stations is on in the car with script handle `handle`, and
/// which of its tracks (index into the station's tracks) the live
/// broadcast is on now; None when it is not one of ours or it plays nothing.
pub(crate) fn now_on(handle: u64) -> Option<(usize, usize)> {
    if handle != OURS_HANDLE.load(Ordering::Relaxed) {
        return None;
    }
    let station = current()?;
    // The song being heard, when the engine plays this station (a pause
    // holds it, as it holds the audio); else the live clock's.
    if let Some(track) = crate::radioengine::playing(station) {
        return Some((station, track));
    }
    let list = LISTS.get()?.get(station)?;
    let lengths: Vec<f64> = list.iter().map(|&(_, s)| s).collect();
    if lengths.is_empty() {
        return None;
    }
    let (i, _) = live_position(&lengths, clock_seconds());
    Some((station, list[i].0))
}

/// Which of our stations (index into `radio::stations()`) the game's
/// current-station native named in the last 400 ms.
pub(crate) fn ours_on() -> Option<usize> {
    current()
}

/// Which of our stations (index into `radio::stations()`) is the one
/// playing now.
fn current() -> Option<usize> {
    if now_ms().saturating_sub(SEEN_MS.load(Ordering::Relaxed)) >= RECENT_MS {
        return None;
    }
    let id = CURRENT.load(Ordering::Relaxed);
    if id == 0 {
        return None;
    }
    crate::radio::stations().iter().position(|s| s.object == id)
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// What the title hands a native handler (hook.rs `Context`).
#[repr(C)]
struct Context {
    args: *mut u64,
    results: *mut u64,
    argc: i32,
    reserved: u32,
}

/// In place of the current-station handler: the handler, then its answer
/// noted.
extern "C" fn current_station(ctx: *mut Context) {
    // SAFETY: the handler as it was (the detour's trampoline).
    let original: extern "C" fn(*mut Context) = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original(ctx);
    // SAFETY: the title's context; its result cells were just written.
    let id = unsafe { if ctx.is_null() || (*ctx).results.is_null() { return } else { *(*ctx).results as u32 } };
    CURRENT.store(id, Ordering::Relaxed);
    SEEN_MS.store(now_ms(), Ordering::Relaxed);
    if id != 0 && crate::radio::stations().iter().any(|s| s.object == id) {
        // SAFETY: the title's context; a native with an argument has its
        // first cell.
        if let Some(h) = unsafe { (!(*ctx).args.is_null() && (*ctx).argc > 0).then(|| *(*ctx).args) } {
            OURS_HANDLE.store(h, Ordering::Relaxed);
        }
    }
}

/// A track of a station's playlist: which of the station's tracks, and its
/// length in seconds.
struct Track {
    info: usize,
    seconds: f64,
}

/// The `.wav` files directly in `dir`, in name order (the legacy station).
pub(crate) fn wav_files(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav"))).collect())
        .unwrap_or_default();
    paths.sort();
    paths
}

/// A WAV file's length, from its header.
fn wav_seconds(path: &Path) -> Result<f64, String> {
    Ok(radiopack::wav::Reader::open(path)?.header().seconds())
}

/// A station's playlist: its tracks that read, with their lengths.
fn playlist(station: &crate::radio::Station) -> Vec<Track> {
    station
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(info, t)| match wav_seconds(&t.path) {
            Ok(seconds) if seconds > 0.0 => Some(Track { info, seconds }),
            Ok(_) => {
                tracing::warn!("radio play: {}: no audio; skipped", t.path.display());
                None
            }
            Err(e) => {
                tracing::warn!("radio play: {}: {e}; skipped", t.path.display());
                None
            }
        })
        .collect()
}

/// Where the live broadcast is now: (track, seconds into it).
pub(crate) fn live_position(lengths: &[f64], clock_seconds: f64) -> (usize, f64) {
    let total: f64 = lengths.iter().sum();
    if total <= 0.0 {
        return (0, 0.0);
    }
    let mut t = clock_seconds.rem_euclid(total);
    for (i, &len) in lengths.iter().enumerate() {
        if t < len {
            return (i, t);
        }
        t -= len;
    }
    (lengths.len() - 1, 0.0)
}

pub(crate) fn clock_seconds() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Reads the playlists and detours the current-station native.
pub fn install(image: usize) {
    let stations = crate::radio::stations();
    let lists: Vec<Vec<Track>> = stations.iter().map(playlist).collect();
    for (s, l) in stations.iter().zip(&lists) {
        if l.is_empty() {
            tracing::warn!("radio play: {:?} has no playable tracks; it stays silent", s.name);
        } else {
            let total: f64 = l.iter().map(|t| t.seconds).sum();
            tracing::info!("radio play: {:?}: {} tracks, {:.0} min, on station {:#010x}", s.name, l.len(), total / 60.0, s.object);
        }
    }
    if lists.iter().all(Vec::is_empty) {
        tracing::warn!("radio play: no station has playable tracks; off");
        return;
    }
    let _ = LISTS.set(lists.iter().map(|l| l.iter().map(|t| (t.info, t.seconds)).collect()).collect());
    crate::radiolevel::measure_missing();
    let at = image + CURRENT_STATION;
    // SAFETY: a native handler of the loaded image, named by its id; the
    // loader refuses displaced bytes it cannot move; the hook has the
    // handler's signature.
    if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, current_station as *const () as usize, &ORIGINAL) } {
        tracing::warn!("radio play: the current-station native not detoured: {e}; off");
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_position_wraps_through_the_playlist() {
        let lengths = [100.0, 50.0];
        assert_eq!(live_position(&lengths, 30.0), (0, 30.0));
        assert_eq!(live_position(&lengths, 120.0), (1, 20.0));
        assert_eq!(live_position(&lengths, 160.0), (0, 10.0));
        assert_eq!(live_position(&[], 5.0), (0, 0.0));
    }
}
