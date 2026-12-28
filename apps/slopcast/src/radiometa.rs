//! Our stations' own slots: an audio metadata chunk of ours, loaded by the
//! title's own loader before it builds the stations (docs/CUSTOM-SLOTS.md,
//! RADIO-FEATURES.md "The metadata loader"). When any of it fails, there are
//! no stations of ours in the title, and [`why_missing`] says why.
//!
//! The chunk is a music one (type `0x56`, the kind the base stations are
//! in) made from the packs by radiochunk.rs. No file is added beside the
//! game and no game file is changed: it is handed to the loader through the
//! title's `memory:` device. For research, `SLOPCAST_META=<file>` in
//! slopcast.ini loads that chunk in place of ours (as `metawriter.py` writes
//! it; relative to the mod's folder unless absolute).
//!
//! * At start, the station build `t+0x1dff060` is detoured. It runs once
//!   per process, at the first session init after the audio core starts
//!   (guarded by [`STATIONS_BUILT`]); if it ran already, nothing is done.
//! * At its entry, on the title's thread: the chunk is copied into the
//!   title's memory (its allocator; never freed, the chunk may point into
//!   it), named `memory:$<ptr>,<size>,0:slopcast_music_common.dat` by the
//!   title's own [`MEMORY_FILE_NAME`], and loaded into the music
//!   manager (index 2) by [`LOAD_CHUNK`] as `SlopcastCommon`, followed by
//!   the two calls the title's loader makes after a load ([`CHUNK_FIXUP`],
//!   [`CHUNK_NOTIFY`]). Then the build runs as it would.
//! * Each step is logged, with the manager's chunk count before and after,
//!   and after the build the owner's station count and which of its
//!   stations are the chunk's.

use std::ffi::CString;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::addr::Addr;

/// The station build: `build(owner)`. Its first bytes are pushes and a
/// `sub rsp` (no branch, nothing relative), so it can be detoured.
const STATIONS_BUILD: Addr = Addr(0x1df_f060);
/// The byte set to 1 once the build ran (`0x1475918a0` in build 1794606036).
const STATIONS_BUILT: Addr = Addr(0x759_18a0);
/// `manager(index) -> mgr`: the audio metadata manager of a type
/// (0 GameObjects, 1 Sounds, 2 Music, 3 Speech, ...).
const META_MANAGER: Addr = Addr(0x4dd_b100);
/// `load(mgr, chunk name, path, also "<path>_common", enable) -> loaded`.
const LOAD_CHUNK: Addr = Addr(0x1bd_3030);
/// `fixup(mgr, chunk name)` and `notify(index, chunk name)`: what the
/// loader calls for each chunk it loaded.
const CHUNK_FIXUP: Addr = Addr(0x194_7630);
const CHUNK_NOTIFY: Addr = Addr(0x198_04c0);
/// `memory_file_name(buf, buf size, data, size, free on close, name)`.
const MEMORY_FILE_NAME: Addr = Addr(0x14e_7eb0);

/// Music's manager index: the base stations' chunk is
/// `config/music_common.dat86.rel`, and the station build asks for manager 2.
const MUSIC: u64 = 2;
/// The chunk's name in the manager, and the label in its memory path
/// (`common` in it, as the base chunks' paths have).
const CHUNK_NAME: &str = "SlopcastCommon";
const LABEL: &str = "slopcast_music_common.dat";
/// The manager's chunk count (u16), the owner's station list and count.
const MGR_CHUNK_COUNT: usize = 0x60;
const OWNER_STATIONS: usize = 0x40;
const OWNER_STATION_COUNT: usize = 0x840;
/// A station object's record pointer, and the record's id.
const STATION_RECORD: usize = 0x360;
const RECORD_ID: usize = 0x8;
/// The base game's station count.
const BASE_STATIONS: u32 = 141;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CHUNK: OnceLock<Vec<u8>> = OnceLock::new();
static DONE: AtomicBool = AtomicBool::new(false);
/// Why there is no chunk of ours in the title.
static OFF: Mutex<Option<String>> = Mutex::new(None);

/// The chunk file asked for, if any.
fn asked() -> Option<PathBuf> {
    let v = std::env::var("SLOPCAST_META").ok().filter(|v| !v.trim().is_empty())?;
    let p = PathBuf::from(v.trim());
    if p.is_absolute() {
        return Some(p);
    }
    let dir = std::env::var_os("SLOPCAST_DIR").map_or_else(|| PathBuf::from("."), PathBuf::from);
    Some(dir.join(p))
}

pub fn wanted() -> bool {
    asked().is_some()
}

/// Why a station of ours is not one of the title's.
pub fn why_missing() -> String {
    OFF.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| "the game did not build them".into())
}

fn set_off(why: String) {
    *OFF.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
}

/// Makes the chunk for the stations with these numbers and detours the
/// station build. Call right after `addr::init`, as early as possible: the
/// build runs once.
pub fn start(image: usize, numbers: &[u32]) {
    let done = match chunk(numbers) {
        Ok(Some((bytes, what))) => install(image, bytes, &what),
        Ok(None) => return,
        Err(e) => Err(e),
    };
    if let Err(e) = done {
        tracing::warn!("radio meta: off: {e}");
        set_off(e);
    }
}

/// The chunk to load and what it is; `None` when there is no station.
fn chunk(numbers: &[u32]) -> Result<Option<(Vec<u8>, String)>, String> {
    if let Some(path) = asked() {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.len() < 16 || bytes.len() > 64 << 20 {
            return Err(format!("{}: {} bytes is not a chunk", path.display(), bytes.len()));
        }
        return Ok(Some((bytes, path.display().to_string())));
    }
    let most = crate::radiochunk::MOST;
    if numbers.len() > most {
        tracing::warn!("radio meta: {} stations, and the title has room for {most}", numbers.len());
    }
    Ok(crate::radiochunk::build(numbers).map(|b| (b, format!("the chunk for {} station(s)", numbers.len().min(most)))))
}

fn install(image: usize, bytes: Vec<u8>, what: &str) -> Result<(), String> {
    let size = bytes.len();
    let _ = CHUNK.set(bytes);
    IMAGE.store(image, Ordering::Relaxed);
    for (name, a) in [
        ("the station build", STATIONS_BUILD),
        ("its done flag", STATIONS_BUILT),
        ("the metadata managers", META_MANAGER),
        ("the chunk load", LOAD_CHUNK),
        ("the chunk fixup", CHUNK_FIXUP),
        ("the chunk notify", CHUNK_NOTIFY),
        ("the memory file name", MEMORY_FILE_NAME),
    ] {
        if image + a == 0 {
            return Err(format!("{name} (title+{a:#x}) was not found in this build"));
        }
    }
    if read_u8(image + STATIONS_BUILT) == Some(1) {
        return Err("the stations were built already (the mod started too late)".into());
    }
    let at = image + STATIONS_BUILD;
    // SAFETY: the build's start in this image; its displaced bytes are found
    // by decoding and refused if they branch or are relative; the hook takes
    // and passes on the four argument registers and returns what it returns.
    unsafe { crate::detour::detour_found(at, at + 0x20, build as *const () as usize, &ORIGINAL) }
        .map_err(|e| format!("the station build at title+{STATIONS_BUILD:#x} not detoured: {e}"))?;
    tracing::info!("radio meta: {what} ({size} bytes) will be loaded before the station build");
    Ok(())
}

/// In place of the station build: our chunk first (once), then the build.
extern "C" fn build(a: u64, b: u64, c: u64, d: u64) -> u64 {
    let image = IMAGE.load(Ordering::Relaxed);
    if !DONE.swap(true, Ordering::AcqRel) {
        match load(image) {
            Ok(line) => tracing::info!("radio meta: {line}"),
            Err(e) => {
                tracing::warn!("radio meta: not loaded: {e}");
                set_off(e);
            }
        }
    }
    // SAFETY: the build as it was (the detour's trampoline), with its arguments.
    let original: extern "C" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    let r = original(a, b, c, d);
    report(a as usize);
    r
}

/// Loads the chunk into the music manager; a line for the log.
fn load(image: usize) -> Result<String, String> {
    let chunk = CHUNK.get().ok_or("no chunk")?;
    // SAFETY: the title's functions at their resolved addresses, called on
    // the title's own thread (inside the station build) with the arguments
    // the title's loader passes them (RADIO-FEATURES.md).
    unsafe {
        let manager: extern "C" fn(u64) -> usize = std::mem::transmute(image + META_MANAGER);
        let mgr = manager(MUSIC);
        if !crate::title::readable(mgr, 0x100) {
            return Err(format!("the music manager is {mgr:#x}"));
        }
        let before = read_u16(mgr + MGR_CHUNK_COUNT).unwrap_or(0);
        let data = crate::radioslot::title_alloc(image, chunk.len())?;
        std::ptr::copy_nonoverlapping(chunk.as_ptr(), data as *mut u8, chunk.len());

        let label = leak(LABEL);
        let mut path = vec![0u8; 256];
        let name_it: extern "C" fn(*mut u8, u32, usize, i32, u8, *const u8) = std::mem::transmute(image + MEMORY_FILE_NAME);
        name_it(path.as_mut_ptr(), path.len() as u32, data, chunk.len() as i32, 0, label);
        let end = path.iter().position(|&b| b == 0).unwrap_or(path.len());
        let shown = String::from_utf8_lossy(&path[..end]).into_owned();
        // Kept for the process's life: the loader may keep the path.
        let path = Box::leak(path.into_boxed_slice()).as_ptr();

        let name = leak(CHUNK_NAME);
        let load_chunk: extern "C" fn(usize, *const u8, *const u8, u8, u8) -> u8 = std::mem::transmute(image + LOAD_CHUNK);
        let loaded = load_chunk(mgr, name, path, 0, 0) != 0;
        if !loaded {
            return Err(format!("the loader refused {shown} (chunks {before})"));
        }
        let fixup: extern "C" fn(usize, *const u8) = std::mem::transmute(image + CHUNK_FIXUP);
        fixup(mgr, name);
        let notify: extern "C" fn(u64, *const u8) = std::mem::transmute(image + CHUNK_NOTIFY);
        notify(MUSIC, name);
        let after = read_u16(mgr + MGR_CHUNK_COUNT).unwrap_or(0);
        Ok(format!("{CHUNK_NAME} loaded from {shown} ({} bytes at {data:#x}); music chunks {before} -> {after}", chunk.len()))
    }
}

/// After the build: the owner's station count and the chunk's stations in
/// its list. The list is sorted by the records' menu order, so a new
/// station can sit before a base one (`48548c26`, order 99000).
fn report(owner: usize) {
    if !crate::title::readable(owner, OWNER_STATION_COUNT + 4) {
        tracing::info!("radio meta: station build done; owner {owner:#x} not readable");
        return;
    }
    let count = read_u32(owner + OWNER_STATION_COUNT).unwrap_or(0);
    let mut ours = Vec::new();
    let chunk = CHUNK.get().map_or(&[][..], Vec::as_slice);
    for i in 0..count.min(256) {
        let station = read_u64(owner + OWNER_STATIONS + i as usize * 8).unwrap_or(0) as usize;
        let record = read_u64(station + STATION_RECORD).unwrap_or(0) as usize;
        match read_u32(record + RECORD_ID) {
            Some(id) if names(chunk, id) => ours.push(format!("{i}: {id:08x} (object {station:#x})")),
            Some(_) => {}
            None => tracing::warn!("radio meta: station {i} (object {station:#x}): record unreadable"),
        }
    }
    tracing::info!(
        "radio meta: station build done: {count} stations (base {BASE_STATIONS}){}{}",
        if ours.is_empty() { "; none of the chunk's" } else { "; the chunk's: " },
        ours.join(", ")
    );
}

/// Whether the chunk holds `id`. Every object starts at any byte, so every
/// position is looked at.
fn names(chunk: &[u8], id: u32) -> bool {
    chunk.windows(4).any(|w| w == id.to_le_bytes())
}

fn leak(s: &str) -> *const u8 {
    CString::new(s).map_or(std::ptr::null(), |c| Box::leak(c.into_boxed_c_str()).as_ptr().cast())
}

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    crate::radiotable::read_into(at, &mut b).then_some(b)
}

fn read_u8(at: usize) -> Option<u8> {
    read::<1>(at).map(|b| b[0])
}

fn read_u16(at: usize) -> Option<u16> {
    read::<2>(at).map(u16::from_le_bytes)
}

fn read_u32(at: usize) -> Option<u32> {
    read::<4>(at).map(u32::from_le_bytes)
}

fn read_u64(at: usize) -> Option<u64> {
    read::<8>(at).map(u64::from_le_bytes)
}
