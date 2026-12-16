//! Hardware watchpoints on the station array (`SLOPCAST_WATCH=1` in
//! slopcast.ini, with the radio probe and the table search on): which code
//! of the title reads the array, and its owner's header, while the station
//! menu is used.
//!
//! Run 8 showed that lowering the owner's count did not change the menu:
//! the menu builds lists of its own (pointers into the array, with menu
//! positions) that are gone when it closes. This finds the code that does:
//!
//! * the table search (radiotable.rs) records the array and its owner's
//!   header (`FOUND`);
//! * F11 arms four data watchpoints (the processor's debug registers) on
//!   every thread of the process: the header's pointer and its count, the
//!   array's first entry, and entry 12; each thread is suspended for the
//!   moment its registers are set;
//! * a vectored exception handler takes each hit (a single-step exception
//!   after the reading instruction), records the instruction address, the
//!   watchpoint, and the return addresses it finds on the stack into fixed
//!   slots (no allocation, no lock), and lets the thread go on;
//! * after [`WINDOW`] (the probe's baseline and its automatic menu
//!   openings) every thread's watchpoints are cleared, and
//!   `radio-watch.log` lists the code addresses by hit count, as offsets in
//!   the title's image, each with the stacks of its first hits.
//!
//! With `SLOPCAST_WATCH_AT=+0x840:4,+0x964:4,...` (at most four) the
//! watchpoints go on those offsets (hex, then length 1/2/4/8) of the radio
//! owner instead, found through the title's global at [`OWNER_GLOBAL`] (run
//! 10: it points at the owner; its station objects are at +0x40, count at
//! +0x840), and no table search is needed.
//!
//! The title's data is not written. Threads made after arming are not
//! watched. A thread stops being watched after [`MOST`] hits in all.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, CONTEXT, EXCEPTION_POINTERS, GetThreadContext, RemoveVectoredExceptionHandler, SetThreadContext,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
};

/// The title's global that points at the radio owner (build 1794606036's
/// image offset; checked before use: the owner's first word must point into
/// the image).
const OWNER_GLOBAL: usize = 0xab5_cdf8;

/// `SLOPCAST_WATCH_AT`: owner offsets and lengths.
pub(crate) fn parse_at(text: &str) -> Vec<(usize, usize)> {
    text.split(',')
        .filter_map(|t| {
            let (off, len) = t.trim().trim_start_matches('+').split_once(':')?;
            let off = usize::from_str_radix(off.trim_start_matches("0x"), 16).ok()?;
            let len: usize = len.trim().parse().ok()?;
            matches!(len, 1 | 2 | 4 | 8).then_some((off, len))
        })
        .take(4)
        .collect()
}

/// How long the watchpoints stay armed.
pub const WINDOW: Duration = Duration::from_secs(45);
/// Hits recorded at most.
const MOST: usize = 600;
/// Return addresses kept per hit (title addresses found on the stack).
const FRAMES: usize = 6;
/// Stack words looked through for return addresses.
const STACK_WORDS: usize = 48;

const SINGLE_STEP: i32 = 0x8000_0004_u32 as i32;
const CONTINUE_EXECUTION: i32 = -1;
const CONTINUE_SEARCH: i32 = 0;
const CONTEXT_DEBUG_REGISTERS: u32 = 0x0010_0010;

/// One slot per hit: watchpoint number, instruction address, milliseconds
/// since arming, then return addresses.
const SLOT: usize = 3 + FRAMES;
static HITS: [AtomicU64; MOST * SLOT] = [const { AtomicU64::new(0) }; MOST * SLOT];
static NEXT: AtomicUsize = AtomicUsize::new(0);
static ARMED_AT: AtomicU64 = AtomicU64::new(0);
static IMAGE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_END: AtomicUsize = AtomicUsize::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn wanted() -> bool {
    std::env::var("SLOPCAST_WATCH").as_deref() == Ok("1")
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Dr7 for `slots` (address, length in bytes 1/2/4/8): local enable, break
/// on read or write.
pub(crate) fn dr7(slots: &[(usize, usize)]) -> u64 {
    let mut v = 0u64;
    for (i, &(_, len)) in slots.iter().enumerate().take(4) {
        let len_bits = match len {
            1 => 0b00,
            2 => 0b01,
            8 => 0b10,
            _ => 0b11,
        };
        v |= 1 << (i * 2); // Ln
        v |= 0b11 << (16 + i * 4); // R/Wn: read or write
        v |= len_bits << (18 + i * 4); // LENn
    }
    v
}

/// The exception handler: a hit of ours is recorded and the thread goes
/// on; anything else is left to the other handlers.
unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system hands a valid record and context.
    let (record, ctx) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    if record.ExceptionCode != SINGLE_STEP || ctx.Dr6 & 0xf == 0 || !RUNNING.load(Ordering::Relaxed) {
        return CONTINUE_SEARCH;
    }
    let which = (ctx.Dr6 & 0xf).trailing_zeros() as u64;
    ctx.Dr6 = 0;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    if n >= MOST {
        // Enough: this thread stops being watched.
        ctx.Dr7 = 0;
        return CONTINUE_EXECUTION;
    }
    let base = n * SLOT;
    HITS[base].store(which + 1, Ordering::Relaxed);
    HITS[base + 1].store(ctx.Rip, Ordering::Relaxed);
    HITS[base + 2].store(now_ms().saturating_sub(ARMED_AT.load(Ordering::Relaxed)), Ordering::Relaxed);
    let (image, end) = (IMAGE.load(Ordering::Relaxed) as u64, IMAGE_END.load(Ordering::Relaxed) as u64);
    let mut kept = 0;
    for i in 0..STACK_WORDS {
        if kept >= FRAMES {
            break;
        }
        // SAFETY: the words just above the stack pointer of the thread that
        // took the exception: its own committed stack.
        let w = unsafe { *((ctx.Rsp as usize + i * 8) as *const u64) };
        if w >= image && w < end {
            HITS[base + 3 + kept].store(w, Ordering::Relaxed);
            kept += 1;
        }
    }
    CONTINUE_EXECUTION
}

/// GetThreadContext wants its CONTEXT 16-byte aligned; windows-sys does not
/// declare that alignment.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// Sets every other thread's debug registers to `slots` (none: cleared).
/// Returns the threads changed.
fn set_all(slots: &[(usize, usize)]) -> usize {
    let me = unsafe { GetCurrentThreadId() };
    let pid = unsafe { GetCurrentProcessId() };
    // SAFETY: a snapshot of the system's threads, closed below.
    let snap: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return 0;
    }
    let mut entry = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
    let mut changed = 0;
    let mut ok = unsafe { Thread32First(snap, &mut entry) } != 0;
    while ok {
        if entry.th32OwnerProcessID == pid && entry.th32ThreadID != me {
            // SAFETY: a thread of this process, suspended while its registers
            // are read and written, then resumed; the handle is closed.
            unsafe {
                let t = OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if !t.is_null() {
                    if SuspendThread(t) != u32::MAX {
                        let mut boxed: Box<Aligned> = Box::new(std::mem::zeroed());
                        let ctx = &mut boxed.0;
                        ctx.ContextFlags = CONTEXT_DEBUG_REGISTERS;
                        if GetThreadContext(t, ctx) != 0 {
                            let addr = |i: usize| slots.get(i).map_or(0, |s| s.0 as u64);
                            ctx.Dr0 = addr(0);
                            ctx.Dr1 = addr(1);
                            ctx.Dr2 = addr(2);
                            ctx.Dr3 = addr(3);
                            ctx.Dr6 = 0;
                            ctx.Dr7 = dr7(slots);
                            if SetThreadContext(t, ctx) != 0 {
                                changed += 1;
                            }
                        }
                        ResumeThread(t);
                    }
                    CloseHandle(t);
                }
            }
        }
        ok = unsafe { Thread32Next(snap, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snap) };
    changed
}

/// Arms the watchpoints on what the table search found, waits
/// [`WINDOW`], clears them and writes `radio-watch.log` in `dir`. On a
/// thread of its own; a second call while one runs does nothing.
pub fn start(image: usize, dir: &Path) {
    if RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let dir = dir.to_path_buf();
    let _ = std::thread::Builder::new().name("slopcast radio watch".into()).spawn(move || {
        run(image, &dir);
        RUNNING.store(false, Ordering::Release);
    });
}

fn run(image: usize, dir: &Path) {
    let path = dir.join("radio-watch.log");
    if let Ok(at) = std::env::var("SLOPCAST_WATCH_AT") {
        return run_owner(image, &path, &parse_at(&at));
    }
    let Some(found) = *crate::radiotable::FOUND.lock().unwrap_or_else(|e| e.into_inner()) else {
        let _ = std::fs::write(&path, "the station array and its owner were not found yet (the table search runs 30 s after the world began); nothing armed\n");
        tracing::warn!("radio watch: the station array was not found yet; nothing armed");
        return;
    };
    let size = crate::radiotable::image_size(image);
    IMAGE.store(image, Ordering::Relaxed);
    IMAGE_END.store(image + size, Ordering::Relaxed);
    let slots = [
        (found.header, 8),                                         // the owner's pointer to the array
        (found.header + 8, 2),                                     // its count
        (found.table, 4),                                          // entry 0's id
        (found.table + 12 * crate::radiotable::MENU_ENTRY, 4),     // entry 12's id
    ];
    NEXT.store(0, Ordering::Relaxed);
    ARMED_AT.store(now_ms(), Ordering::Relaxed);
    // SAFETY: our handler, first in line; removed below.
    let veh = unsafe { AddVectoredExceptionHandler(1, Some(handler)) };
    let armed = set_all(&slots);
    tracing::info!("radio watch: armed on {armed} threads for {} s: {found:x?}", WINDOW.as_secs());
    std::thread::sleep(WINDOW);
    let cleared = set_all(&[]);
    // Let a hit already taken finish in the handler before it goes.
    std::thread::sleep(Duration::from_millis(200));
    if !veh.is_null() {
        unsafe { RemoveVectoredExceptionHandler(veh) };
    }
    write(&path, image, &found, &slots, armed, cleared);
}

/// Watches offsets of the radio owner (`SLOPCAST_WATCH_AT`).
fn run_owner(image: usize, path: &Path, offsets: &[(usize, usize)]) {
    let owner = read_u64(image + OWNER_GLOBAL).unwrap_or(0) as usize;
    let vtable = read_u64(owner).unwrap_or(0) as usize;
    let size = crate::radiotable::image_size(image);
    if owner == 0 || offsets.is_empty() || vtable < image || vtable >= image + size {
        let _ = std::fs::write(path, format!("the radio owner at title+{OWNER_GLOBAL:#x} is not as expected (owner {owner:#x}, first word {vtable:#x}) or no offsets given; nothing armed\n"));
        tracing::warn!("radio watch: the owner is not as expected; nothing armed");
        return;
    }
    IMAGE.store(image, Ordering::Relaxed);
    IMAGE_END.store(image + size, Ordering::Relaxed);
    let slots: Vec<(usize, usize)> = offsets.iter().map(|&(off, len)| (owner + off, len)).collect();
    let names: Vec<String> = offsets.iter().map(|&(off, len)| format!("owner+{off:#x} ({len} bytes)")).collect();
    NEXT.store(0, Ordering::Relaxed);
    ARMED_AT.store(now_ms(), Ordering::Relaxed);
    // SAFETY: our handler, first in line; removed below.
    let veh = unsafe { AddVectoredExceptionHandler(1, Some(handler)) };
    let armed = set_all(&slots);
    tracing::info!("radio watch: armed on {armed} threads for {} s on owner {owner:#x}: {names:?}", WINDOW.as_secs());
    std::thread::sleep(WINDOW);
    let cleared = set_all(&[]);
    std::thread::sleep(Duration::from_millis(200));
    if !veh.is_null() {
        unsafe { RemoveVectoredExceptionHandler(veh) };
    }
    let head = format!("# radio owner {owner:#x} (from title+{OWNER_GLOBAL:#x})\n");
    write_hits(path, image, &head, &slots, &names, armed, cleared);
}

fn read_u64(at: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    let mut got = 0usize;
    // SAFETY: reads into `b`; fails, not faults, where nothing is mapped.
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            at as *const _,
            b.as_mut_ptr() as *mut _,
            8,
            &mut got,
        )
    };
    (ok != 0 && got == 8).then(|| u64::from_le_bytes(b))
}

fn write(path: &Path, image: usize, found: &crate::radiotable::Found, slots: &[(usize, usize); 4], armed: usize, cleared: usize) {
    let names: Vec<String> = ["the owner's array pointer", "the owner's count", "entry 0 (menu #14)", "entry 12 (menu #3)"].iter().map(|s| s.to_string()).collect();
    let head = format!("# array {:#x} ({} entries), owner header {:#x}\n", found.table, found.entries, found.header);
    write_hits(path, image, &head, slots, &names, armed, cleared);
}

fn write_hits(path: &Path, image: usize, head: &str, slots: &[(usize, usize)], names: &[String], armed: usize, cleared: usize) {
    let total = NEXT.load(Ordering::Relaxed);
    let n = total.min(MOST);
    let mut text = String::new();
    let _ = writeln!(text, "# watchpoints armed on {armed} threads, cleared on {cleared}, for {} s; {total} hits ({n} recorded); addresses below are title+offset", WINDOW.as_secs());
    text.push_str(head);
    for (i, (s, name)) in slots.iter().zip(names).enumerate() {
        let _ = writeln!(text, "#   watchpoint {}: {:#x} ({} bytes) = {name}", i + 1, s.0, s.1);
    }
    // Group by (watchpoint, instruction).
    let mut groups: std::collections::BTreeMap<(u64, u64), (usize, u64, u64, Vec<Vec<u64>>)> = std::collections::BTreeMap::new();
    for h in 0..n {
        let b = h * SLOT;
        let which = HITS[b].load(Ordering::Relaxed);
        let rip = HITS[b + 1].load(Ordering::Relaxed);
        let ms = HITS[b + 2].load(Ordering::Relaxed);
        let frames: Vec<u64> = (0..FRAMES).map(|f| HITS[b + 3 + f].load(Ordering::Relaxed)).filter(|&f| f != 0).collect();
        let g = groups.entry((which, rip)).or_insert((0, ms, ms, Vec::new()));
        g.0 += 1;
        g.1 = g.1.min(ms);
        g.2 = g.2.max(ms);
        if g.3.len() < 3 && !g.3.contains(&frames) {
            g.3.push(frames);
        }
    }
    let rel = |a: u64| if a as usize >= image { format!("title+{:#x}", a as usize - image) } else { format!("{a:#x}") };
    let mut sorted: Vec<_> = groups.into_iter().collect();
    sorted.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    for ((which, rip), (count, first, last, stacks)) in sorted {
        let name = names.get(which as usize - 1).map_or("?", |s| s.as_str());
        let _ = writeln!(text, "\nwatchpoint {which} ({name}): instruction before {}  {count} hits, {:.1} s .. {:.1} s after arming", rel(rip), first as f32 / 1000.0, last as f32 / 1000.0);
        for st in stacks {
            let _ = writeln!(text, "   stack: {}", st.iter().map(|&f| rel(f)).collect::<Vec<_>>().join(" <- "));
        }
    }
    let _ = std::fs::write(path, text);
    tracing::info!("radio watch: {total} hits, written to {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_offsets_are_read_from_the_ini() {
        assert_eq!(parse_at("+0x840:4, +0x964:4,+0xf0:8"), vec![(0x840, 4), (0x964, 4), (0xf0, 8)]);
        // A bad length or text is skipped; at most four are kept.
        assert_eq!(parse_at("+0x10:3,zz,+0x20:2"), vec![(0x20, 2)]);
        assert_eq!(parse_at("+1:1,+2:1,+3:1,+4:1,+5:1").len(), 4);
    }

    #[test]
    fn dr7_enables_each_slot_for_reads_and_writes_with_its_length() {
        // One 8-byte watchpoint: L0, R/W0 = 11, LEN0 = 10.
        assert_eq!(dr7(&[(0x1000, 8)]), 1 | (0b11 << 16) | (0b10 << 18));
        // Slot 1, 2 bytes: L1, R/W1 = 11, LEN1 = 01.
        let v = dr7(&[(0x1000, 8), (0x1008, 2)]);
        assert_eq!(v & (1 << 2), 1 << 2);
        assert_eq!((v >> 20) & 0b11, 0b11);
        assert_eq!((v >> 22) & 0b11, 0b01);
        assert_eq!(dr7(&[]), 0);
    }
}
