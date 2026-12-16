//! Our stations' text in the station menu: the station's name, and the
//! current song's title and artist under its logo, as the game's own
//! stations show them (RADIO-FEATURES.md, runs 21-22).
//!
//! The menu's text is all text labels (32-bit hashes the game turns into
//! text through its loaded text files):
//!
//! * the name: the label in the station's name/logo entry, which for our
//!   stations is the hidden object's id; those ids have no text in the
//!   game, so ours is given for them;
//! * the song: natives 0x2698153dbc2b0b9a (title) and 0x4561e0ba4d1ce9ca
//!   (artist) return labels for the car's current song. Detoured: when the
//!   car asking is the one our station plays on, they return a label of our
//!   own for the track our live broadcast is on (one pair per track, so the
//!   menu sees the song change).
//!
//! Label strings are read through [`LABEL_TEXT`] (`text(label_string,
//! empty_if_missing)`, the label at +0x28); the menu's "does this label
//! exist" check before a song label (native 0x8ba6c1b45c849525) goes
//! through [`TEXT_BY_HASH`] (`text(&hint, hash, flag)`, no label string;
//! run 23: our song labels were given 216 times and never read until it
//! knew them). Both detoured: one of our labels gives our text; any other
//! goes on as before. They run on many game threads under the title's text
//! lock, so the lookup only reads a sorted table published once.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::addr::Addr;

/// `text(label_string, empty_if_missing) -> const char*` and its first
/// bytes (`push rsi; push rbx; sub rsp,28h; mov ebx,edx; mov rsi,rcx`).
pub(crate) const LABEL_TEXT: Addr = Addr(0x150_47c0);
const LABEL_TEXT_ENTRY: [u8; 11] = [0x56, 0x53, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd3, 0x48, 0x89, 0xce];
/// `text(&hint, hash, flag) -> const char*` (null: no such label) and its
/// first bytes (`push rsi; push rdi; push rbx; sub rsp,40h; xor r9d,r9d;
/// xor esi,esi`).
pub(crate) const TEXT_BY_HASH: Addr = Addr(0x375_d280);
const TEXT_BY_HASH_ENTRY: [u8; 12] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x45, 0x31, 0xc9, 0x31, 0xf6];
/// The current song's title and artist natives' handlers, and their first
/// bytes (`push rsi; push rdi; sub rsp,38h`, then the argument count test).
pub(crate) const TRACK_TITLE: Addr = Addr(0x4bf_3a10);
pub(crate) const TRACK_ARTIST: Addr = Addr(0x4bf_39b0);
const TRACK_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38];

/// (label, NUL-terminated UTF-8 text, a song's label), sorted by label;
/// never freed.
static TEXTS: OnceLock<Box<[(u32, &'static [u8], bool)]>> = OnceLock::new();

/// Counters for the log (research, runs 23-24; logged with the probe on):
/// song native calls, those for our car, the labels we gave, the last
/// handle asked with; the text functions' answers for our names and songs.
static SONG_CALLS: AtomicU64 = AtomicU64::new(0);
static SONG_OURS: AtomicU64 = AtomicU64::new(0);
static SONG_GIVEN: AtomicU64 = AtomicU64::new(0);
static SONG_HANDLE: AtomicU64 = AtomicU64::new(0);
static TEXT_NAMES: AtomicU64 = AtomicU64::new(0);
static TEXT_SONGS: AtomicU64 = AtomicU64::new(0);
static BY_HASH_NAMES: AtomicU64 = AtomicU64::new(0);
static BY_HASH_SONGS: AtomicU64 = AtomicU64::new(0);

/// A line with the counters, when they changed since the last one.
pub fn report() -> Option<String> {
    static LAST: std::sync::Mutex<[u64; 7]> = std::sync::Mutex::new([0; 7]);
    let now = [
        SONG_CALLS.load(Ordering::Relaxed),
        SONG_OURS.load(Ordering::Relaxed),
        SONG_GIVEN.load(Ordering::Relaxed),
        TEXT_NAMES.load(Ordering::Relaxed),
        TEXT_SONGS.load(Ordering::Relaxed),
        BY_HASH_NAMES.load(Ordering::Relaxed),
        BY_HASH_SONGS.load(Ordering::Relaxed),
    ];
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == now {
        return None;
    }
    *last = now;
    Some(format!(
        "radio text: song natives asked {} times, {} for our car, {} labels given (last handle {:#x}, ours {:#x}); our names read {} times, our songs {} times; by hash: names {}, songs {}",
        now[0],
        now[1],
        now[2],
        SONG_HANDLE.load(Ordering::Relaxed),
        crate::radioplay::ours_handle(),
        now[3],
        now[4],
        now[5],
        now[6]
    ))
}
static ORIGINAL_TEXT: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_BY_HASH: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_TITLE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_ARTIST: AtomicUsize = AtomicUsize::new(0);

/// The game's label hash (`atStringHash`: joaat, letters folded to lower
/// case, `\` to `/`).
pub(crate) fn label(text: &str) -> u32 {
    let mut h: u32 = 0;
    for b in text.bytes() {
        let c = match b {
            b'A'..=b'Z' => b + 32,
            b'\\' => b'/',
            c => c,
        };
        h = h.wrapping_add(u32::from(c));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The labels of one of our tracks: (title, artist).
pub(crate) fn track_labels(object: u32, track: usize) -> (u32, u32) {
    (label(&format!("pm_radio_{object:08x}_{track}S")), label(&format!("pm_radio_{object:08x}_{track}A")))
}

/// `text` as the menu may show it: the UI's markup characters (`~x~`
/// colour codes, `<x>` tags) taken out, and at most 99 characters.
pub(crate) fn plain(text: &str) -> String {
    let t: String = text.chars().filter(|c| !matches!(c, '~' | '<' | '>' | '\0') && !c.is_control()).take(99).collect();
    t.trim().to_owned()
}

/// The table: every station's object id -> its name, and every track's
/// labels -> its title and artist.
fn build() -> Box<[(u32, &'static [u8], bool)]> {
    let mut out: Vec<(u32, &'static [u8], bool)> = Vec::new();
    let mut add = |label: u32, text: &str, song: bool| {
        let t = plain(text);
        if t.is_empty() {
            return;
        }
        let mut bytes = t.into_bytes();
        bytes.push(0);
        out.push((label, Box::leak(bytes.into_boxed_slice()), song));
    };
    for s in crate::radio::stations() {
        add(s.object, &s.name, false);
        for (i, t) in s.tracks.iter().enumerate() {
            let (title, artist) = track_labels(s.object, i);
            add(title, &t.title, true);
            add(artist, &t.artist, true);
        }
    }
    out.sort_unstable_by_key(|&(l, _, _)| l);
    out.dedup_by_key(|e| e.0);
    out.into_boxed_slice()
}

fn ours(label: u32) -> Option<(*const u8, bool)> {
    let t = TEXTS.get()?;
    t.binary_search_by_key(&label, |&(l, _, _)| l).ok().map(|i| (t[i].1.as_ptr(), t[i].2))
}

/// In place of `text(label_string, empty_if_missing)`.
extern "C" fn label_text(s: *const u8, empty_if_missing: u32) -> *const u8 {
    if !s.is_null() {
        // SAFETY: the title's label string; its label is the u32 at +0x28.
        let label = unsafe { std::ptr::read_unaligned(s.add(0x28).cast::<u32>()) };
        if let Some((text, song)) = ours(label) {
            (if song { &TEXT_SONGS } else { &TEXT_NAMES }).fetch_add(1, Ordering::Relaxed);
            return text;
        }
    }
    // SAFETY: the function as it was (the detour's trampoline).
    let original: extern "C" fn(*const u8, u32) -> *const u8 = unsafe { std::mem::transmute(ORIGINAL_TEXT.load(Ordering::Acquire)) };
    original(s, empty_if_missing)
}

/// In place of `text(&hint, hash, flag)`.
extern "C" fn text_by_hash(hint: *mut u64, hash: u32, flag: u32) -> *const u8 {
    if let Some((text, song)) = ours(hash) {
        (if song { &BY_HASH_SONGS } else { &BY_HASH_NAMES }).fetch_add(1, Ordering::Relaxed);
        return text;
    }
    // SAFETY: the function as it was (the detour's trampoline).
    let original: extern "C" fn(*mut u64, u32, u32) -> *const u8 = unsafe { std::mem::transmute(ORIGINAL_BY_HASH.load(Ordering::Acquire)) };
    original(hint, hash, flag)
}

/// What the title hands a native handler (hook.rs `Context`).
#[repr(C)]
struct Context {
    args: *mut u64,
    results: *mut u64,
    argc: i32,
    reserved: u32,
}

/// After the native as it was: our track's label when the car asking plays
/// one of our stations.
fn song(ctx: *mut Context, original: &AtomicUsize, artist: bool) {
    // SAFETY: the handler as it was (the detour's trampoline).
    let f: extern "C" fn(*mut Context) = unsafe { std::mem::transmute(original.load(Ordering::Acquire)) };
    f(ctx);
    // SAFETY: the title's context: its argument and result cells.
    let handle = unsafe { if ctx.is_null() || (*ctx).args.is_null() || (*ctx).results.is_null() || (*ctx).argc < 1 { return } else { *(*ctx).args } };
    SONG_CALLS.fetch_add(1, Ordering::Relaxed);
    SONG_HANDLE.store(handle, Ordering::Relaxed);
    let Some((station, track)) = crate::radioplay::now_on(handle) else { return };
    SONG_OURS.fetch_add(1, Ordering::Relaxed);
    let s = &crate::radio::stations()[station];
    let (title, by) = track_labels(s.object, track);
    let label = if artist { by } else { title };
    // A track without that text: 0, the game's "no text".
    let value = if ours(label).is_some() {
        SONG_GIVEN.fetch_add(1, Ordering::Relaxed);
        label as i32 as i64 as u64
    } else {
        0
    };
    // SAFETY: the first result cell, written by the handler just above.
    unsafe { *(*ctx).results = value };
}

extern "C" fn track_title(ctx: *mut Context) {
    song(ctx, &ORIGINAL_TITLE, false);
}

extern "C" fn track_artist(ctx: *mut Context) {
    song(ctx, &ORIGINAL_ARTIST, true);
}

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    crate::radiotable::read_into(at, &mut b).then_some(b)
}

/// On unless `SLOPCAST_TEXT=0`.
pub fn wanted() -> bool {
    std::env::var("SLOPCAST_TEXT").as_deref() != Ok("0")
}

/// Builds the text table and detours the three functions.
pub fn install(image: usize) {
    let texts = build();
    let n = texts.len();
    let _ = TEXTS.set(texts);
    let at = image + LABEL_TEXT;
    if read::<11>(at) != Some(LABEL_TEXT_ENTRY) {
        tracing::warn!("radio text: the label text function at title+{LABEL_TEXT:#x} does not start as expected; off");
        return;
    }
    // SAFETY: the start of a title function, its first bytes checked above
    // (no relative operand in the bytes displaced); the hook has its
    // signature.
    if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, label_text as *const () as usize, &ORIGINAL_TEXT) } {
        tracing::warn!("radio text: the label text function not detoured: {e}; off");
        return;
    }
    let at = image + TEXT_BY_HASH;
    if read::<12>(at) != Some(TEXT_BY_HASH_ENTRY) {
        tracing::warn!("radio text: the text-by-hash function at title+{TEXT_BY_HASH:#x} does not start as expected; songs may not show");
    // SAFETY: the start of a title function, its first bytes checked
    // (nothing relative in the 7 displaced); the hook has its signature.
    } else if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, text_by_hash as *const () as usize, &ORIGINAL_BY_HASH) } {
        tracing::warn!("radio text: the text-by-hash function not detoured: {e}; songs may not show");
    }
    for (name, addr, hook, original) in [
        ("title", TRACK_TITLE, track_title as *const () as usize, &ORIGINAL_TITLE),
        ("artist", TRACK_ARTIST, track_artist as *const () as usize, &ORIGINAL_ARTIST),
    ] {
        let at = image + addr;
        if read::<6>(at) != Some(TRACK_ENTRY) {
            tracing::warn!("radio text: the song {name} native at title+{addr:#x} does not start as expected; no song {name}s");
            continue;
        }
        // SAFETY: a native handler of the loaded image, named by its id
        // (resolved), its first bytes checked; the hook has the handler's
        // signature.
        if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, hook, original) } {
            tracing::warn!("radio text: the song {name} native not detoured: {e}");
        }
    }
    tracing::info!("radio text: on, {n} texts (station names, song titles and artists)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_match_the_games_hashes() {
        // RADIO-FEATURES.md: text id 1124's title and artist labels, and "OFF".
        assert_eq!(label("1124S"), 0xe6c1_82d9);
        assert_eq!(label("1124A"), 0xbd15_2f7d);
        assert_eq!(label("9034A"), 0xff36_10a8);
        assert_eq!(label("OFF"), label("off"));
    }

    #[test]
    fn markup_is_taken_out() {
        assert_eq!(plain("  ~r~Red <b>Song</b> "), "rRed bSong/b");
        assert_eq!(plain("Smokin’ and Ridin’"), "Smokin’ and Ridin’");
        assert_eq!(plain(&"x".repeat(200)).len(), 99);
    }

    #[test]
    fn each_track_has_its_own_labels() {
        let (t0, a0) = track_labels(0x29fa_37df, 0);
        let (t1, _) = track_labels(0x29fa_37df, 1);
        let (u0, _) = track_labels(0x1f51_2c01, 0);
        assert!(t0 != a0 && t0 != t1 && t0 != u0);
    }
}
