//! Our stations' logos in the station menu (on unless
//! `SLOPCAST_LOGO_HOOK=0` in slopcast.ini).
//!
//! The title wraps a streamed texture as a UI image by its 64-bit name hash
//! in one function, `image_from_key(creator, request, key, rect)` at
//! [`IMAGE_FROM_KEY`]; a station's name/logo entry carries that key. This
//! detours it:
//!
//! * each of our stations has its own key (radio.rs: a made-up one, or the
//!   legacy station's donor key); its logo (256 x 256 RGBA) is made into a
//!   texture with the title's own create, lock and unlock functions (VODKA
//!   uploads textures written that way), on a script thread ([`tick`]),
//!   with the description of an existing logo's texture as the template;
//! * a call for one of our keys wraps that texture, as the title's function
//!   itself wraps its textures (`image_make`);
//! * the menu only asks for a logo whose key the title's texture lookup
//!   knows (run 20: made-up keys never reached `image_from_key`; the
//!   menu's own check refused them). So the lookup itself is detoured
//!   ([`tex_find`]): a made-up key is looked up as the template logo's, the
//!   check passes, and the hook then draws the station's own texture;
//! * if the lookup cannot be detoured, each made-up key is added to its
//!   hashed index ([`TEX_INDEX_BUCKETS`]) instead, pointing at the template
//!   logo's texture, and put back if the title rebuilds the index
//!   ([`INDEX_EVERY_MS`]). This was the only way until 1.5.2, and does
//!   nothing while the index is off: the title turns it off when it loads
//!   another texture pack (a mod's `.ttpf`), and looks keys up without it;
//! * while a station's texture is not made, its key is drawn as the
//!   fallback of `SLOPCAST_LOGO_SWAP=<template>,<fallback>`, if set;
//! * with the probe on, every call is counted by key into
//!   `radio-logo-calls.log` beside slopcast.log (research).
//!
//! Only the textures it made are written.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use crate::addr::Addr;

/// `image_from_key` and its first instructions: four pushes and a
/// `sub rsp`, nothing relative. Every address here is resolved (modsig's
/// radio group), keyed by its RVA in build 1794606036.
pub(crate) const IMAGE_FROM_KEY: Addr = Addr(0x403_7a10);
const ENTRY: [u8; 9] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x58];
/// The radio owner's global and its array of name/logo entries.
const OWNER_GLOBAL: Addr = crate::radioslot::OWNER_GLOBAL;
/// `tex_find(key) -> texinfo` (texinfo +6: u16 slot), the slot table's
/// pointer (16-byte slots, +0 the texture), the texture's description at
/// +0x38 (16 bytes: u16 width, u16 height, ... +7 format, +8 tiling,
/// +0xA u16 levels).
pub(crate) const TEX_FIND: Addr = Addr(0x4f6_6960);
/// `push rsi; sub rsp, 0x20`: the five bytes a detour displaces.
const TEX_FIND_ENTRY: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];
pub(crate) const TEX_SLOTS: Addr = Addr(0x9c3_e108);
/// `tex_create(0, &desc, 2, 2, 0, bind, 1, &zero16, 0, 0) -> texture`,
/// `tex_lock(&block)` (block +0x30 texture, +0x38 level, +0x3C mode 2 =
/// write; after: +0 rows, +8 pitch), `tex_unlock(&block)`, and
/// `image_make(creator+0x18, texture, 0, request+0x10, 0x3fffff, key,
/// &rect)`, the call `image_from_key` makes for its own textures.
pub(crate) const TEX_CREATE: Addr = Addr(0x520_4e60);
pub(crate) const TEX_LOCK: Addr = Addr(0x512_1690);
pub(crate) const TEX_UNLOCK: Addr = Addr(0x4e8_abe0);
pub(crate) const IMAGE_MAKE: Addr = Addr(0x403_6f20);
/// The texture lookup's hashed index (`tex_find`'s fast path): its on/off
/// byte, a u16 entry count per bucket, and per bucket a pointer to its
/// entries, sorted by their low 41 bits (the key >> 23); the bits above
/// name the mip file and the texinfo. A key's bucket is key & 0xfff.
pub(crate) const TEX_INDEX_ON: Addr = Addr(0x929_df18);
pub(crate) const TEX_INDEX_COUNTS: Addr = Addr(0x929_df20);
pub(crate) const TEX_INDEX_BUCKETS: Addr = Addr(0x929_ff30);
const INDEX_KEY: u64 = (1 << 41) - 1;
/// How often the index is looked at (its state, and our entries in it).
const INDEX_EVERY_MS: u64 = 3000;
/// R8G8B8A8_UNORM.
const FORMAT_RGBA8: u8 = 28;
/// Failed attempts to make one texture before giving up on it (waiting for
/// the template's texture to load is not one).
const ATTEMPTS_MAX: u32 = 10;

/// One of our stations' logos: its key, the station (index into
/// `radio::stations()`), its texture once made, and the attempts so far.
struct Logo {
    key: u64,
    station: usize,
    texture: AtomicUsize,
    attempts: AtomicU32,
}

static LOGOS: OnceLock<Vec<Logo>> = OnceLock::new();
static NEXT_TRY_MS: AtomicU64 = AtomicU64::new(0);
static DRAWN_OURS: AtomicU64 = AtomicU64::new(0);
static STATUS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

const SLOTS: usize = 256;
static KEYS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static COUNTS: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];
static THREADS: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];
static TOTAL: AtomicU64 = AtomicU64::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SWAP_FROM: AtomicU64 = AtomicU64::new(0);
static SWAP_TO: AtomicU64 = AtomicU64::new(0);
static SWAPPED: AtomicU64 = AtomicU64::new(0);

pub fn wanted() -> bool {
    std::env::var("SLOPCAST_LOGO_HOOK").as_deref() != Ok("0")
}

/// `SLOPCAST_LOGO_SWAP`: the key asked for and the key used instead.
pub(crate) fn parse_swap(text: &str) -> Option<(u64, u64)> {
    let (a, b) = text.split_once(',')?;
    let hex = |t: &str| u64::from_str_radix(t.trim().trim_start_matches("0x"), 16).ok().filter(|&v| v != 0);
    Some((hex(a)?, hex(b)?))
}

fn count(key: u64) {
    TOTAL.fetch_add(1, Ordering::Relaxed);
    let mut i = ((key ^ (key >> 29)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as usize & (SLOTS - 1);
    for _ in 0..SLOTS {
        let k = KEYS[i].load(Ordering::Relaxed);
        if k == key {
            COUNTS[i].fetch_add(1, Ordering::Relaxed);
            return;
        }
        if k == 0 && KEYS[i].compare_exchange(0, key, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            // SAFETY: plain query.
            THREADS[i].store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Ordering::Relaxed);
            COUNTS[i].fetch_add(1, Ordering::Relaxed);
            return;
        }
        if KEYS[i].load(Ordering::Relaxed) == key {
            COUNTS[i].fetch_add(1, Ordering::Relaxed);
            return;
        }
        i = (i + 1) & (SLOTS - 1);
    }
}

/// The stream tick's logo request, `request(key, flags) -> entry`: one
/// request entry per key, holding levels against the key's texture slot.
/// Two keys on one slot (our alias) broke that bookkeeping: after a tab
/// switch the slot was never loaded again (run 28). Our keys are requested
/// as the template's key, so there is one entry, as for the legacy station.
pub(crate) const LOGO_REQUEST: Addr = Addr(0x3e4_2300);
const LOGO_REQUEST_ENTRY: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
static ORIGINAL_REQUEST: AtomicUsize = AtomicUsize::new(0);
static REQUESTS_REMAPPED: AtomicU64 = AtomicU64::new(0);

/// The key the title is to look up or request for `key`: the template's for
/// one of ours made up, if there is a template; any other as it is.
fn title_key(key: u64, template: u64) -> u64 {
    if template != 0 && crate::radio::is_made_up(key) { template } else { key }
}

static ORIGINAL_FIND: AtomicUsize = AtomicUsize::new(0);
/// The lookup is detoured: our keys need no entry in its index.
static FIND_HOOKED: AtomicBool = AtomicBool::new(false);

/// In place of `tex_find(key)`, which the title calls on many threads: one
/// of our keys finds the template's texture, with the index on or off.
extern "C" fn tex_find(key: u64) -> usize {
    // SAFETY: the function as it was (the detour's trampoline).
    let original: extern "C" fn(u64) -> usize = unsafe { std::mem::transmute(ORIGINAL_FIND.load(Ordering::Acquire)) };
    original(title_key(key, SWAP_FROM.load(Ordering::Relaxed)))
}

/// In place of `request(key, flags)` (the other two argument registers
/// passed on as they came).
extern "C" fn logo_request(key: u64, flags: u64, a3: u64, a4: u64) -> usize {
    let asked = key;
    let key = title_key(asked, SWAP_FROM.load(Ordering::Relaxed));
    if key != asked {
        REQUESTS_REMAPPED.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: the function as it was (the detour's trampoline).
    let original: extern "C" fn(u64, u64, u64, u64) -> usize = unsafe { std::mem::transmute(ORIGINAL_REQUEST.load(Ordering::Acquire)) };
    original(key, flags, a3, a4)
}

/// Our logos asked for, drawn (the image made), and refused (no image).
static OURS_ASKED: AtomicU64 = AtomicU64::new(0);
static OURS_MADE: AtomicU64 = AtomicU64::new(0);
static OURS_NULL: AtomicU64 = AtomicU64::new(0);

/// The logo counters, for the log.
pub fn counters() -> (u64, u64, u64, u64) {
    (OURS_ASKED.load(Ordering::Relaxed), OURS_MADE.load(Ordering::Relaxed), OURS_NULL.load(Ordering::Relaxed), REQUESTS_REMAPPED.load(Ordering::Relaxed))
}

/// In place of `image_from_key`: counted; one of our keys wraps its
/// texture (or, not made yet, draws the fallback); any other key is the
/// function as it was.
extern "C" fn image_from_key(creator: usize, request: usize, key: u64, rect: usize) -> usize {
    count(key);
    let image = IMAGE.load(Ordering::Relaxed);
    if let Some(logo) = LOGOS.get().and_then(|l| l.iter().find(|l| l.key == key)) {
        OURS_ASKED.fetch_add(1, Ordering::Relaxed);
        let ours = logo.texture.load(Ordering::Acquire);
        if ours != 0 && image != 0 {
            if let (Some(c), Some(r)) = (read::<8>(creator + 0x18), read::<4>(request + 0x10)) {
                let mut place = Rect([0.0; 4]);
                if rect != 0 {
                    if let Some(b) = read::<16>(rect) {
                        for (i, v) in place.0.iter_mut().enumerate() {
                                *v = f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
                        }
                    }
                }
                DRAWN_OURS.fetch_add(1, Ordering::Relaxed);
                // SAFETY: the title's own image maker, with the arguments
                // `image_from_key` gives it for its textures, our texture in
                // place of the slot's.
                let make: extern "C" fn(u64, usize, u64, u64, u64, u64, *const Rect) -> usize = unsafe { std::mem::transmute(image + IMAGE_MAKE) };
                let made = make(u64::from_le_bytes(c), ours, 0, u64::from(u32::from_le_bytes(r)), 0x3f_ffff, key, &place);
                (if made != 0 { &OURS_MADE } else { &OURS_NULL }).fetch_add(1, Ordering::Relaxed);
                return made;
            }
        }
        let fallback = SWAP_TO.load(Ordering::Relaxed);
        if fallback != 0 {
            SWAPPED.fetch_add(1, Ordering::Relaxed);
            return original(creator, request, fallback, rect);
        }
    }
    original(creator, request, key, rect)
}

/// The function as it was (the detour's trampoline).
fn original(creator: usize, request: usize, key: u64, rect: usize) -> usize {
    // SAFETY: the trampoline, with the function's four arguments.
    let original: extern "C" fn(usize, usize, u64, usize) -> usize = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original(creator, request, key, rect)
}

/// The rectangle `image_make` takes, aligned as the title keeps it.
#[repr(C, align(16))]
struct Rect([f32; 4]);

static IMAGE: AtomicUsize = AtomicUsize::new(0);

fn status(text: String) {
    tracing::info!("radio logo image: {text}");
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = text;
}

/// Whether `at..at+len` is committed, writable memory.
fn writable(at: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: fills `m`.
    if unsafe { VirtualQuery(at as *const _, &mut m, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
        return false;
    }
    let end = m.BaseAddress as usize + m.RegionSize;
    m.State == 0x1000 && matches!(m.Protect & 0xff, 0x04 | 0x08 | 0x40 | 0x80) && at + len <= end
}

/// On the mod's native hook (a script thread): makes our stations'
/// textures, one per call. While the template's texture is not loaded it
/// looks again every two seconds, for as long as it takes; a failure is
/// tried again at most [`ATTEMPTS_MAX`] times.
pub fn tick(image: usize) {
    if !crate::radio::ready() || IMAGE.load(Ordering::Acquire) == 0 {
        return;
    }
    let Some(logos) = LOGOS.get() else { return };
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    let template = match SWAP_FROM.load(Ordering::Relaxed) {
        0 => stations(image).first().map_or(0, |&(k, _)| k),
        k => k,
    };
    if now >= NEXT_INDEX_MS.load(Ordering::Relaxed) {
        NEXT_INDEX_MS.store(now + INDEX_EVERY_MS, Ordering::Relaxed);
        let hooked = FIND_HOOKED.load(Ordering::Relaxed);
        if index_on(image, hooked) && !hooked {
            aliases(image, logos, template);
        }
    }
    let Some(logo) = logos.iter().find(|l| l.texture.load(Ordering::Relaxed) == 0 && l.attempts.load(Ordering::Relaxed) < ATTEMPTS_MAX) else { return };
    if now < NEXT_TRY_MS.load(Ordering::Relaxed) {
        return;
    }
    let station = &crate::radio::stations()[logo.station];
    match make_texture(image, template, &station.logo) {
        Ok(t) => {
            logo.texture.store(t, Ordering::Release);
            status(format!("{:?}: texture {t:#x} made and filled; drawn for key {:#018x}", station.name, logo.key));
        }
        Err(NotMade::Waiting(e)) => {
            NEXT_TRY_MS.store(now + 2000, Ordering::Relaxed);
            // Said once, not every two seconds.
            let text = format!("waiting to make the logos: {e}");
            if *STATUS.lock().unwrap_or_else(|e| e.into_inner()) != text {
                status(text);
            }
        }
        Err(NotMade::Failed(e)) => {
            let n = logo.attempts.fetch_add(1, Ordering::Relaxed) + 1;
            NEXT_TRY_MS.store(now + 2000, Ordering::Relaxed);
            status(format!("{:?}: attempt {n}: not made: {e}", station.name));
        }
    }
}

static NEXT_INDEX_MS: AtomicU64 = AtomicU64::new(0);

/// Whether the title's texture index is on; said in the log when it
/// changes (`hooked`: our logos do not need it).
fn index_on(image: usize, hooked: bool) -> bool {
    /// 0 before the first look, then 1 for off and 2 for on.
    static SAID: AtomicU32 = AtomicU32::new(0);
    let on = read::<1>(image + TEX_INDEX_ON) == Some([1]);
    if SAID.swap(1 + u32::from(on), Ordering::Relaxed) != 1 + u32::from(on) {
        match (on, hooked) {
            (true, _) => tracing::info!("radio logo: the title's texture index is on"),
            (false, true) => tracing::info!("radio logo: the title's texture index is off (another mod's texture pack does that); our logos do not need it"),
            (false, false) => tracing::warn!("radio logo: the title's texture index is off (another mod's texture pack does that): our stations' logos cannot be added to it and will not show"),
        }
    }
    on
}

/// Where a key's bucket keeps its entry count and its entries' pointer.
fn bucket(image: usize, key: u64) -> (usize, usize) {
    let b = (key & 0xfff) as usize;
    (image + TEX_INDEX_COUNTS + b * 2, image + TEX_INDEX_BUCKETS + b * 8)
}

/// A key's bucket: its count, its entries' pointer, and the entries.
fn bucket_entries(image: usize, key: u64) -> Option<(usize, usize, u16, usize, Vec<u64>)> {
    let (count_at, ptr_at) = bucket(image, key);
    let n = read::<2>(count_at).map(u16::from_le_bytes)?;
    let ptr = read::<8>(ptr_at).map(u64::from_le_bytes)? as usize;
    let mut raw = vec![0u8; usize::from(n) * 8];
    if ptr == 0 || !crate::radiotable::read_into(ptr, &mut raw) {
        return None;
    }
    Some((count_at, ptr_at, n, ptr, raw.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8]))).collect()))
}

/// The index entry of `key`, if the lookup knows it.
fn index_entry(image: usize, key: u64) -> Option<u64> {
    bucket_entries(image, key)?.4.into_iter().find(|e| e & INDEX_KEY == key >> 23)
}

/// Adds `key` to the index, naming the texture of `like` (the bits above
/// the key part of the template's entry). Returns the bucket's new count.
fn index_add(image: usize, key: u64, like: u64) -> Result<u16, String> {
    let (count_at, ptr_at, n, ptr, mut entries) = bucket_entries(image, key).ok_or("its bucket cannot be read")?;
    if !entries.windows(2).all(|w| w[0] & INDEX_KEY <= w[1] & INDEX_KEY) {
        return Err(format!("bucket {:#05x} is not sorted as expected", key & 0xfff));
    }
    if n == u16::MAX {
        return Err("the bucket is full".into());
    }
    entries.push((key >> 23) | (like & !INDEX_KEY));
    entries.sort_by_key(|e| e & INDEX_KEY);
    let bytes: Vec<u8> = entries.iter().flat_map(|e| e.to_le_bytes()).collect();
    let block = crate::radioslot::title_alloc(image, bytes.len())?;
    // SAFETY: a fresh block of `bytes.len()` bytes from the title's allocator.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), block as *mut u8, bytes.len()) };
    // The title may have rebuilt the bucket meanwhile: then leave it.
    if read::<8>(ptr_at).map(u64::from_le_bytes) != Some(ptr as u64) || read::<2>(count_at).map(u16::from_le_bytes) != Some(n) {
        return Err("the bucket changed while it was copied; tried again later".into());
    }
    // SAFETY: the bucket's pointer and count, read and checked above. The
    // pointer goes first: until the count follows, a lookup sees the first
    // `n` entries of the new array, still sorted. Each write is one store.
    unsafe {
        std::ptr::write_volatile(ptr_at as *mut u64, block as u64);
        std::ptr::write_volatile(count_at as *mut u16, n + 1);
    }
    Ok(n + 1)
}

/// Puts each made-up key in the index, which is on (once, and again after a
/// rebuild). Only while the lookup is not detoured.
///
/// The entry names the texture of a base station the menu shows (the
/// first of the name/logo array that is neither ours nor the template or
/// fallback of `SLOPCAST_LOGO_SWAP`): the menu only asks for a logo
/// whose texture is loaded, and it loads the logos it shows each time the
/// radio tab opens. A logo it never shows (the template, Thrillbilly) is
/// unloaded when the player switches tab and never loaded again (run 25:
/// our logo vanished after Vehicle / On Demand and back).
fn aliases(image: usize, logos: &[Logo], template: u64) {
    // Run 28: pointing at a shown station's logo (AfroBank FM) made THAT
    // logo vanish too after a tab switch: releasing our key releases the
    // shared texture. So the target is the template (a logo the menu never
    // shows); our logo still vanishes after a tab switch (open).
    let target = Some(template).filter(|&k| k != 0).or_else(|| {
        let skip = [SWAP_FROM.load(Ordering::Relaxed), SWAP_TO.load(Ordering::Relaxed)];
        stations(image).into_iter().map(|(k, _)| k).find(|&k| k != 0 && !crate::radio::is_made_up(k) && !skip.contains(&k))
    });
    let Some((target, like)) = target.and_then(|k| index_entry(image, k).map(|e| (k, e))) else {
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!("radio logo: no base station logo in the texture index to point our logo keys at; made-up keys cannot be added");
        }
        return;
    };
    static TOLD: AtomicU64 = AtomicU64::new(0);
    if TOLD.swap(target, Ordering::Relaxed) != target {
        tracing::info!("radio logo: our logo keys point at the texture of base logo {target:#018x}, which the menu keeps loaded");
    }
    for logo in logos.iter().filter(|l| crate::radio::is_made_up(l.key)) {
        if index_entry(image, logo.key).is_some() {
            continue;
        }
        let name = &crate::radio::stations()[logo.station].name;
        match index_add(image, logo.key, like) {
            Ok(n) => tracing::info!("radio logo: {name:?}: key {:#018x} added to the texture index (bucket {:#05x}, {n} entries)", logo.key, logo.key & 0xfff),
            Err(e) => tracing::warn!("radio logo: {name:?}: key {:#018x} not added to the texture index: {e}", logo.key),
        }
    }
}

/// Why a texture was not made.
#[derive(Debug)]
enum NotMade {
    /// The template's texture is not loaded yet: it can still come.
    Waiting(String),
    Failed(String),
}

impl From<String> for NotMade {
    fn from(e: String) -> Self {
        NotMade::Failed(e)
    }
}

impl From<&str> for NotMade {
    fn from(e: &str) -> Self {
        NotMade::Failed(e.into())
    }
}

/// A 256 x 256 texture of `rgba`, described as the texture of `donor`'s
/// logo (the template) but RGBA8, one level, not tiled.
fn make_texture(image: usize, donor: u64, rgba: &[u8]) -> Result<usize, NotMade> {
    if donor == 0 {
        return Err("no template logo key (SLOPCAST_LOGO_SWAP, or the menu's first entry)".into());
    }
    if rgba.len() != 256 * 256 * 4 {
        return Err(format!("the logo has {} bytes, not 256 x 256 RGBA", rgba.len()).into());
    }
    // The donor's texture, as image_from_key finds it.
    // SAFETY: the title's lookup of a texture by key, with its argument.
    let find: extern "C" fn(u64) -> usize = unsafe { std::mem::transmute(image + TEX_FIND) };
    let info = find(donor);
    if info == 0 {
        return Err(NotMade::Waiting(format!("the donor {donor:#018x} is not found yet")));
    }
    let slot = read::<2>(info + 6).map(u16::from_le_bytes).ok_or("the texinfo cannot be read")? as usize;
    let slots = read::<8>(image + TEX_SLOTS).map(u64::from_le_bytes).ok_or("the slot table cannot be read")? as usize;
    let texture = read::<8>(slots + slot * 16).map(u64::from_le_bytes).ok_or("the slot cannot be read")? as usize;
    if texture == 0 {
        return Err(NotMade::Waiting(format!("the donor's slot {slot} holds no texture yet")));
    }
    let mut desc = read::<16>(texture + 0x38).ok_or("the donor's description cannot be read")?;
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
    status(format!("donor texture {texture:#x} (slot {slot}): description {}", hex(&desc)));
    let (w, h) = (u16::from_le_bytes([desc[0], desc[1]]), u16::from_le_bytes([desc[2], desc[3]]));
    if (w, h) != (256, 256) {
        return Err(format!("the donor is {w}x{h}, not 256x256: nothing made").into());
    }
    desc[7] = FORMAT_RGBA8;
    desc[8] = 0;
    desc[0xa..0xc].copy_from_slice(&1u16.to_le_bytes());
    let bind: u64 = std::env::var("SLOPCAST_LOGO_BIND").ok().and_then(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).ok()).unwrap_or(8);
    let zero16 = Rect([0.0; 4]);
    status(format!("creating 256x256 RGBA8, bind {bind:#x}, description {}", hex(&desc)));
    // SAFETY: the title's texture create, with the arguments its own
    // template passes (subagent report), on a script thread.
    let create: extern "C" fn(u64, *const u8, u64, u64, u64, u64, u64, *const Rect, u64, u64) -> usize = unsafe { std::mem::transmute(image + TEX_CREATE) };
    let ours = create(0, desc.as_ptr(), 2, 2, 0, bind, 1, &zero16, 0, 0);
    if ours == 0 {
        return Err("the title's create gave no texture".into());
    }
    let mem = read::<8>(ours + 0x18).map(u64::from_le_bytes).unwrap_or(0);
    let made = read::<16>(ours + 0x38).map_or_else(|| "unreadable".into(), |d| hex(&d));
    status(format!("created {ours:#x}: +0x18 {mem:#x}, description {made}"));
    // Lock for writing, fill, unlock.
    #[repr(C, align(16))]
    struct Block([u8; 64]);
    let mut block = Block([0; 64]);
    block.0[0x30..0x38].copy_from_slice(&(ours as u64).to_le_bytes());
    block.0[0x3c..0x40].copy_from_slice(&2u32.to_le_bytes());
    // SAFETY: the title's lock, with the block its template fills.
    let lock: extern "C" fn(*mut Block) -> usize = unsafe { std::mem::transmute(image + TEX_LOCK) };
    let unlock: extern "C" fn(*mut Block) -> usize = unsafe { std::mem::transmute(image + TEX_UNLOCK) };
    lock(&mut block);
    let rows = u64::from_le_bytes(block.0[0..8].try_into().unwrap_or([0; 8])) as usize;
    let pitch = u32::from_le_bytes(block.0[8..12].try_into().unwrap_or([0; 4])) as usize;
    status(format!("locked: rows at {rows:#x}, pitch {pitch}"));
    if rows == 0 || !(1024..=65536).contains(&pitch) || !writable(rows, pitch * 255 + 1024) {
        unlock(&mut block);
        return Err(format!("the lock gave rows {rows:#x} with pitch {pitch}: not written (the texture stays, unused)").into());
    }
    for y in 0..256 {
        // SAFETY: the locked rows, checked committed and writable above;
        // 1024 bytes of row `y`.
        unsafe { std::ptr::copy_nonoverlapping(rgba[y * 1024..].as_ptr(), (rows + y * pitch) as *mut u8, 1024) };
    }
    unlock(&mut block);
    Ok(ours)
}

pub(crate) fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    crate::radiotable::read_into(at, &mut b).then_some(b)
}

/// The station each logo key belongs to, from the live name/logo array.
fn stations(image: usize) -> Vec<(u64, u32)> {
    let Some(owner) = read::<8>(image + OWNER_GLOBAL).map(u64::from_le_bytes) else { return Vec::new() };
    let owner = owner as usize;
    let (Some(array), Some(counts)) = (read::<8>(owner + 8).map(u64::from_le_bytes), read::<4>(owner + 0x10).map(u32::from_le_bytes)) else { return Vec::new() };
    (0..(counts & 0xffff) as usize)
        .filter_map(|i| {
            let e = read::<0x18>(array as usize + i * 0x18)?;
            let station = u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
            let key = u64::from_le_bytes([e[8], e[9], e[10], e[11], e[12], e[13], e[14], e[15]]);
            Some((key, station))
        })
        .collect()
}

/// Detours `image_from_key` and starts the log writer.
pub fn install(image: usize, dir: &Path) {
    if !crate::detour::starts_as(image + IMAGE_FROM_KEY, &ENTRY) {
        tracing::warn!("radio logo hook: image_from_key at title+{IMAGE_FROM_KEY:#x} does not start as expected; off");
        return;
    }
    if let Some((from, to)) = std::env::var("SLOPCAST_LOGO_SWAP").ok().as_deref().and_then(parse_swap) {
        SWAP_FROM.store(from, Ordering::Relaxed);
        SWAP_TO.store(to, Ordering::Relaxed);
        tracing::info!("radio logo hook: template logo {from:#018x}; fallback {to:#018x} while a station's texture is not made");
    }
    let logos = crate::radio::stations()
        .iter()
        .enumerate()
        .map(|(station, s)| Logo { key: s.key, station, texture: AtomicUsize::new(0), attempts: AtomicU32::new(0) })
        .collect();
    let _ = LOGOS.set(logos);
    let at = image + IMAGE_FROM_KEY;
    // SAFETY: the start of a title function, its first bytes checked above
    // (no relative operand); the hook has its four-argument signature.
    if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, image_from_key as *const () as usize, &ORIGINAL) } {
        tracing::warn!("radio logo hook: not detoured: {e}; off");
        return;
    }
    let at = image + TEX_FIND;
    if SWAP_FROM.load(Ordering::Relaxed) == 0 {
        tracing::warn!("radio logo hook: no template key (SLOPCAST_LOGO_SWAP): our logo keys go in the texture index");
    } else if !crate::detour::starts_as(at, &TEX_FIND_ENTRY) {
        tracing::warn!("radio logo hook: the texture lookup at title+{TEX_FIND:#x} does not start as expected; our logo keys go in the texture index");
    // SAFETY: the start of a title function, its first bytes checked (a push
    // and a `sub rsp`, nothing relative); the hook has its signature.
    } else if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, tex_find as *const () as usize, &ORIGINAL_FIND) } {
        tracing::warn!("radio logo hook: the texture lookup not detoured: {e}; our logo keys go in the texture index");
    } else {
        FIND_HOOKED.store(true, Ordering::Relaxed);
        tracing::info!("radio logo hook: our logo keys are looked up as the template's");
    }
    // From here [`tick`] works, on another thread: it must know by now
    // whether the lookup is detoured.
    IMAGE.store(image, Ordering::Release);
    // The per-key call log is research output: only with the probe on.
    if !crate::radioprobe::wanted() {
        let at = image + LOGO_REQUEST;
    if SWAP_FROM.load(Ordering::Relaxed) == 0 {
        tracing::warn!("radio logo hook: no template key (SLOPCAST_LOGO_SWAP): logos may vanish after a tab switch");
    } else if !crate::detour::starts_as(at, &LOGO_REQUEST_ENTRY) {
        tracing::warn!("radio logo hook: the logo request at title+{LOGO_REQUEST:#x} does not start as expected; logos may vanish after a tab switch");
    // SAFETY: the start of a title function, its first bytes checked (8
    // pushes, nothing relative); the hook passes all four argument
    // registers on.
    } else if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, logo_request as *const () as usize, &ORIGINAL_REQUEST) } {
        tracing::warn!("radio logo hook: the logo request not detoured: {e}; logos may vanish after a tab switch");
    }
    tracing::info!("radio logo hook: on");
        return;
    }
    tracing::info!("radio logo hook: on, writing radio-logo-calls.log");
    let path = dir.join("radio-logo-calls.log");
    let _ = std::thread::Builder::new().name("slopcast radio logo hook".into()).spawn(move || write_loop(image, path));
}

fn write_loop(image: usize, path: PathBuf) {
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let names = stations(image);
        let mut rows: Vec<(u32, u64, u32)> = (0..SLOTS)
            .filter_map(|i| {
                let k = KEYS[i].load(Ordering::Relaxed);
                (k != 0).then(|| (COUNTS[i].load(Ordering::Relaxed), k, THREADS[i].load(Ordering::Relaxed)))
            })
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut text = String::new();
        let _ = writeln!(text, "# image_from_key calls: {} in all, {} keys; swapped {} times; drawn with our texture {} times", TOTAL.load(Ordering::Relaxed), rows.len(), SWAPPED.load(Ordering::Relaxed), DRAWN_OURS.load(Ordering::Relaxed));
        let made = LOGOS.get().map_or(0, |l| l.iter().filter(|l| l.texture.load(Ordering::Relaxed) != 0).count());
        let _ = writeln!(text, "# our textures made: {made}; last: {}", STATUS.lock().unwrap_or_else(|e| e.into_inner()));
        let _ = writeln!(text, "# calls, key, first thread, station whose logo it is");
        for (n, key, thread) in rows {
            let station = names.iter().find(|(k, _)| *k == key).map_or(String::new(), |(_, s)| format!("station {s:08x}"));
            let _ = writeln!(text, "{n:7} {key:#018x} t{thread} {station}");
        }
        let _ = std::fs::write(&path, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swap_names_two_keys() {
        assert_eq!(parse_swap("4565e7460cd71e92, 0x718dc4e912037335"), Some((0x4565_e746_0cd7_1e92, 0x718d_c4e9_1203_7335)));
        assert_eq!(parse_swap("4565e7460cd71e92"), None);
        assert_eq!(parse_swap("0,1"), None);
    }

    #[test]
    fn only_made_up_keys_become_the_templates() {
        let (ours, base, template) = (crate::radio::made_up_key(0x1f51_2c01), 0x718d_c4e9_1203_7335, 0x4565_e746_0cd7_1e92);
        assert_eq!(title_key(ours, template), template);
        assert_eq!(title_key(base, template), base);
        assert_eq!(title_key(template, template), template);
        assert_eq!(title_key(ours, 0), ours, "no template: left as it is");
    }

    #[test]
    fn keys_are_counted_once_each() {
        count(0x1111);
        count(0x1111);
        count(0x2222);
        let n = |k: u64| (0..SLOTS).find(|&i| KEYS[i].load(Ordering::Relaxed) == k).map(|i| COUNTS[i].load(Ordering::Relaxed));
        assert_eq!(n(0x1111), Some(2));
        assert_eq!(n(0x2222), Some(1));
    }
}
