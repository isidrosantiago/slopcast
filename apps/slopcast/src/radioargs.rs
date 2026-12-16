//! The arguments and results of chosen script natives
//! (`SLOPCAST_ARGS=1` in slopcast.ini, with the radio probe on): the
//! candidates the radio probe found (radioprobe.rs) are detoured by their
//! 64-bit ids, and each call writes one line to `radio-args.log`: its
//! argument cells, its result cells, and for each cell that points at
//! readable memory, the bytes there and any text they hold. The radio
//! probe's MARK lines are written there too, so each call sits beside the
//! step that caused it. Read only: every handler runs as it was.
//!
//! A call whose arguments, the first 32 bytes each pointer argument points
//! at, and results are the same as that native's previous call is only
//! counted (run 6: the station changed event always gets the same pointer,
//! only what it points at changes); the next different call says how many
//! were skipped (`same xN`), so a native called every frame does not use up
//! its lines before the steps that matter.
//!
//! `SLOPCAST_ARGS_IDS=<id>,<id>...` (hex) replaces the built-in list.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

/// The radio probe's candidates (run 2, 2026-12-16): menu = every opening
/// of the station menu, and nothing else.
const CANDIDATES: [(u64, &str); 21] = [
    (0x334fa1e99a0a0520, "station changed (next, prev, off, on; not a plain menu opening)"),
    (0x383462bd52ad0e50, "radio on (22 calls)"),
    (0xedfa1696dfaa29ef, "radio off"),
    (0x2383ce86e9d52467, "menu; 8 calls, 18-20 in some states"),
    (0x329ee9ee5730da8c, "menu; 48-157 calls by state"),
    (0x635b9dbec306df1d, "menu; 41 calls"),
    (0x5f92584040affa8b, "menu; 4 calls"),
    (0x9fea8fb799f9c643, "menu; count grew each step, reset by radio on"),
    (0xdfe5f354c7fb0e05, "menu; count grew each step, reset by radio on"),
    (0xa1607a446d5b2865, "menu; once"),
    (0xaf7ab7a9697d509f, "menu; once"),
    (0xd77e69a98e3441c5, "menu; once"),
    (0x79d1ff578d38c62b, "menu; once"),
    (0x6701043b76f92249, "menu; once"),
    (0xb4856771ba4c94bc, "menu; once"),
    (0xa2bd4f18e965537b, "menu; once"),
    (0xeb6e2ca502645108, "menu; once"),
    (0xbe0f39bfdf49c015, "menu; once"),
    (0xdbab40d05dcf1c47, "menu; once"),
    (0x6fb8352b1760566e, "menu; once, not at radio off"),
    (0x1a7c08ec2f2ad549, "menu; twice"),
];

const MOST: usize = 24;
/// Calls of one native written at most (the busiest runs ~41 per opening).
const CALLS: u64 = 4000;
/// Bytes shown where a cell points.
const SHOWN: usize = 48;

static ORIGINAL: [AtomicUsize; MOST] = [const { AtomicUsize::new(0) }; MOST];
static ID: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static SEEN: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
/// Lines written per native, the previous call's fingerprint, and the
/// calls skipped since the last line.
static WRITTEN: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static LAST: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static SAME: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];

/// A fingerprint of a call's arguments and results (FNV-1a over the cells).
pub(crate) fn fingerprint(args: &[u64], results: &[u64]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &v in args.iter().chain([&u64::MAX]).chain(results) {
        h = (h ^ v).wrapping_mul(0x0100_0000_01b3);
    }
    h
}
static OUT: Mutex<Option<(std::fs::File, Instant)>> = Mutex::new(None);

pub fn wanted() -> bool {
    std::env::var("SLOPCAST_ARGS").as_deref() == Ok("1")
}

/// What the title hands a handler (hook.rs `Context`).
#[repr(C)]
struct Context {
    args: *mut u64,
    results: *mut u64,
    argc: i32,
    reserved: u32,
}

unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn ReadProcessMemory(process: isize, at: usize, to: *mut u8, len: usize, read: *mut usize) -> i32;
}

/// `len` bytes at `at`, or none where they cannot be read (never faults).
fn read(at: usize, len: usize) -> Option<Vec<u8>> {
    if at < 0x1_0000 || at >> 47 != 0 {
        return None;
    }
    let mut to = vec![0u8; len];
    let mut got = 0usize;
    // SAFETY: writes at most `len` bytes into `to`; fails, not faults, on
    // memory that cannot be read.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at, to.as_mut_ptr(), len, &mut got) };
    (ok != 0 && got == len).then_some(to)
}

fn cells(at: usize, n: usize) -> Vec<u64> {
    read(at, n * 8).map_or_else(Vec::new, |b| b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8]))).collect())
}

/// The bytes a cell points at, as hex, and the text they start with (four
/// printable characters or more, UTF-8 or UTF-16).
fn pointee(v: u64) -> Option<String> {
    let b = read(v as usize, SHOWN)?;
    let mut s = String::new();
    for (i, x) in b.iter().enumerate() {
        if i != 0 && i % 8 == 0 {
            s.push(' ');
        }
        let _ = write!(s, "{x:02x}");
    }
    let narrow: String = b.iter().take_while(|&&c| (0x20..0x7f).contains(&c)).map(|&c| c as char).collect();
    let wide: String = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| (0x20..0x7f).contains(&c)).map(|c| c as u8 as char).collect();
    if narrow.len() >= 4 {
        let _ = write!(s, "  \"{narrow}\"");
    } else if wide.len() >= 4 {
        let _ = write!(s, "  u\"{wide}\"");
    }
    Some(s)
}

/// A cell as its likely kinds: an integer, a float when it looks like one.
fn cell(v: u64) -> String {
    let lo = v as u32;
    let f = f32::from_bits(lo);
    if v >> 32 == 0 && lo > 0x3000_0000 && lo < 0x5000_0000 && f.is_finite() {
        format!("{v:#x} (f {f})")
    } else if v >> 32 == 0 && lo < 100_000 {
        format!("{lo}")
    } else {
        format!("{v:#x}")
    }
}

fn on_call(slot: usize, ctx: *mut Context) {
    let original = ORIGINAL[slot].load(Ordering::Acquire);
    // SAFETY: the handler as it was (the detour's trampoline).
    let call: extern "C" fn(*mut Context) = unsafe { std::mem::transmute(original) };
    let n = SEEN[slot].fetch_add(1, Ordering::Relaxed);
    if WRITTEN[slot].load(Ordering::Relaxed) >= CALLS || ctx.is_null() {
        call(ctx);
        return;
    }
    // SAFETY: the title's context for this call: read before and after the
    // handler, through the checked reader for everything it points at.
    let (args, results, argc) = unsafe { ((*ctx).args as usize, (*ctx).results as usize, ((*ctx).argc.max(0) as usize).min(16)) };
    let before = cells(args, argc);
    call(ctx);
    let after_args = cells(args, argc);
    let res = cells(results, 3);
    // What each argument points at belongs to the call too.
    let pointed: Vec<u64> = before.iter().flat_map(|&v| cells(v as usize, 4)).collect();
    let print = fingerprint(&[before.as_slice(), pointed.as_slice()].concat(), &res);
    if LAST[slot].swap(print, Ordering::Relaxed) == print {
        SAME[slot].fetch_add(1, Ordering::Relaxed);
        return;
    }
    WRITTEN[slot].fetch_add(1, Ordering::Relaxed);
    let same = SAME[slot].swap(0, Ordering::Relaxed);
    let mut line = String::new();
    let _ = write!(line, "{:#018x} #{} argc {argc} args [", ID[slot].load(Ordering::Relaxed), n + 1);
    line.push_str(&before.iter().map(|&v| cell(v)).collect::<Vec<_>>().join(", "));
    line.push_str("] -> [");
    line.push_str(&res.iter().map(|&v| cell(v)).collect::<Vec<_>>().join(", "));
    line.push(']');
    if same > 0 {
        let _ = write!(line, " (after {same} calls the same as the one before)");
    }
    for (i, &v) in before.iter().enumerate() {
        if let Some(p) = pointee(v) {
            let _ = write!(line, "\n      arg{i} @{v:#x}: {p}");
        }
        if after_args.get(i).is_some_and(|&a| a != v) {
            let _ = write!(line, "\n      arg{i} changed to {}", cell(after_args[i]));
        }
    }
    if let Some(p) = res.first().and_then(|&v| pointee(v)) {
        let _ = write!(line, "\n      result @{:#x}: {p}", res[0]);
    }
    write_line(&line);
}

fn write_line(text: &str) {
    if let Ok(mut out) = OUT.lock() {
        if let Some((f, started)) = out.as_mut() {
            let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let _ = writeln!(f, "{:.2} {:02}:{:02}:{:02}Z {text}", started.elapsed().as_secs_f32(), s / 3600 % 24, s / 60 % 60, s % 60);
            let _ = f.flush();
        }
    }
}

/// A line from the radio probe (its marks), when the log is open.
pub fn note(text: &str) {
    write_line(text);
}

macro_rules! slots {
    ($($n:literal $name:ident),*) => {
        $(extern "C" fn $name(ctx: *mut Context) { on_call($n, ctx) })*
        const HOOKS: [extern "C" fn(*mut Context); MOST] = [$($name),*];
    };
}
slots!(0 s0, 1 s1, 2 s2, 3 s3, 4 s4, 5 s5, 6 s6, 7 s7, 8 s8, 9 s9, 10 s10, 11 s11, 12 s12, 13 s13, 14 s14, 15 s15, 16 s16, 17 s17, 18 s18, 19 s19, 20 s20, 21 s21, 22 s22, 23 s23);

/// The ids to watch: `SLOPCAST_ARGS_IDS`, else the candidates.
fn ids() -> Vec<(u64, String)> {
    match std::env::var("SLOPCAST_ARGS_IDS") {
        Ok(list) if !list.trim().is_empty() => list
            .split(',')
            .filter_map(|t| u64::from_str_radix(t.trim().trim_start_matches("0x"), 16).ok())
            .map(|id| (id, "from SLOPCAST_ARGS_IDS".to_owned()))
            .take(MOST)
            .collect(),
        _ => CANDIDATES.iter().map(|&(id, why)| (id, why.to_owned())).collect(),
    }
}

/// Detours each chosen native's handler (`handlers`: start RVA and id, from
/// the radio probe's scan) and opens `radio-args.log` in `dir`.
pub fn install(image: usize, handlers: &[(u32, u64)], dir: &Path) {
    let path = dir.join("radio-args.log");
    let Ok(mut file) = std::fs::File::create(&path) else {
        tracing::warn!("radio args: {} cannot be made", path.display());
        return;
    };
    let _ = writeln!(file, "# seconds since start, wall clock (UTC), native id, call number, argc, args [cells] -> results [3 cells]");
    let _ = writeln!(file, "# small cells are shown as integers, float-looking ones with (f ...); pointed-at bytes and text below a call");
    let mut placed = 0;
    for (slot, (id, why)) in ids().into_iter().enumerate() {
        let found: Vec<u32> = handlers.iter().filter(|&&(_, h)| h == id).map(|&(r, _)| r).collect();
        let [rva] = found[..] else {
            let _ = writeln!(file, "# {id:#018x}: {} handlers found, not watched", found.len());
            continue;
        };
        ID[slot].store(id, Ordering::Relaxed);
        let at = image + rva as usize;
        // SAFETY: a native handler of the loaded image, named by its id in
        // the scan; the loader decodes the displaced bytes and refuses a
        // branch or RIP-relative operand among them; the hook has the
        // handler's signature; the other threads are suspended while it
        // writes.
        match unsafe { crate::detour::detour_found(at, at + 0x30, HOOKS[slot] as *const () as usize, &ORIGINAL[slot]) } {
            Ok(()) => {
                placed += 1;
                let _ = writeln!(file, "# {id:#018x} at title+{rva:#x}: watched ({why})");
            }
            Err(e) => {
                let _ = writeln!(file, "# {id:#018x} at title+{rva:#x}: not watched: {e}");
                tracing::warn!("radio args: {id:#x} not detoured: {e}");
            }
        }
    }
    if let Ok(mut out) = OUT.lock() {
        *out = Some((file, Instant::now()));
    }
    tracing::info!("radio args: {placed} natives watched, writing {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_read_as_their_likely_kinds() {
        assert_eq!(cell(7), "7");
        assert_eq!(cell(0x3f80_0000), "0x3f800000 (f 1)");
        assert_eq!(cell(0x1_0000_0000), "0x100000000");
        assert_eq!(cell(0xdead_beef), "0xdeadbeef");
    }

    #[test]
    fn a_fingerprint_tells_arguments_from_results() {
        assert_eq!(fingerprint(&[1, 2], &[3]), fingerprint(&[1, 2], &[3]));
        assert_ne!(fingerprint(&[1, 2], &[3]), fingerprint(&[1], &[2, 3]));
        assert_ne!(fingerprint(&[1, 2], &[3]), fingerprint(&[1, 2], &[4]));
    }

    #[test]
    fn the_candidates_fit_and_are_distinct() {
        assert!(CANDIDATES.len() <= MOST);
        let mut ids: Vec<u64> = CANDIDATES.iter().map(|c| c.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), CANDIDATES.len());
    }
}
