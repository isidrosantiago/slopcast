//! Detours and byte patches of the title's code for the mods-folder DLL
//! (apps\slopcast), under the names the mod's shared files call in larp
//! (`crate::detour::detour_found`, `crate::detour::patch`).
//!
//! In larp these run before any title code. A mods-folder DLL may install
//! them while the title runs, so every write is made with the process's
//! other threads suspended and none of them inside the bytes changed.
//! Displaced instructions are copied as they are: a function whose first
//! instructions branch or address relative to RIP is refused, as is one
//! with a branch back into the displaced bytes.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, OpKind};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, CONTEXT_CONTROL_AMD64, FlushInstructionCache, GetThreadContext};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_SUSPEND_RESUME,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetourError {
    /// The code at the address is not what a detour can move.
    OtherCode(usize),
    /// The bytes before a patch are not the ones expected.
    Mismatch(usize),
    /// No executable page within reach of a rel32.
    NoRoom(usize),
    Protect(usize),
    /// A thread stayed inside the bytes to change.
    Busy(usize),
}

impl std::fmt::Display for DetourError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DetourError::OtherCode(a) => write!(f, "the code at {a:#x} cannot be moved (a branch, a RIP-relative operand, or a jump into it)"),
            DetourError::Mismatch(a) => write!(f, "the code at {a:#x} is not the code the patch was written for"),
            DetourError::NoRoom(a) => write!(f, "no free page near {a:#x}"),
            DetourError::Protect(a) => write!(f, "the code at {a:#x} cannot be made writable"),
            DetourError::Busy(a) => write!(f, "a thread stayed inside the code at {a:#x}"),
        }
    }
}

impl std::error::Error for DetourError {}

/// Executable pages near the title, carved into stubs.
struct Pages {
    /// (page start, bytes used)
    pages: Vec<(usize, usize)>,
}

static PAGES: Mutex<Pages> = Mutex::new(Pages { pages: Vec::new() });
const PAGE: usize = 0x1_0000;
const STUB: usize = 64;

fn near(a: usize, b: usize) -> bool {
    let d = a.abs_diff(b);
    d < 0x7000_0000
}

/// A stub of `STUB` bytes within rel32 reach of `target`.
fn stub_near(target: usize) -> Result<usize, DetourError> {
    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = pages.pages.iter_mut().find(|(start, used)| near(*start, target) && used + STUB <= PAGE) {
        let at = p.0 + p.1;
        p.1 += STUB;
        return Ok(at);
    }
    let base = target & !(PAGE - 1);
    for step in 1..0x6000usize {
        for candidate in [base.wrapping_sub(step * PAGE), base.wrapping_add(step * PAGE)] {
            if candidate < 0x1_0000 || candidate >> 47 != 0 {
                continue;
            }
            // SAFETY: asks for fresh memory at a free address; fails if taken.
            let got = unsafe { VirtualAlloc(candidate as *const _, PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
            if got != 0 && near(got, target) {
                pages.pages.push((got, STUB));
                return Ok(got);
            }
        }
    }
    Err(DetourError::NoRoom(target))
}

/// Instructions from `at`, decoded from the bytes there.
///
/// # Safety
/// `len` bytes at `at` are readable.
unsafe fn decode(at: usize, len: usize) -> Vec<Instruction> {
    // SAFETY: by contract.
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, len) };
    let mut d = Decoder::with_ip(64, bytes, at as u64, DecoderOptions::NONE);
    let mut out = Vec::new();
    while d.can_decode() {
        let i = d.decode();
        if i.is_invalid() {
            break;
        }
        out.push(i);
    }
    out
}

fn is_branch(i: &Instruction) -> bool {
    !matches!(i.flow_control(), FlowControl::Next)
}

fn near_target(i: &Instruction) -> Option<u64> {
    matches!(i.op0_kind(), OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64).then(|| i.near_branch_target())
}

/// Where the jump at `at` goes, if `at` starts with one another mod's hook
/// writes: `jmp rel32`, or `jmp [rip+0]` and the address.
///
/// # Safety
/// 14 bytes at `at` are readable.
pub unsafe fn jump_target(at: usize) -> Option<usize> {
    // SAFETY: by contract.
    let b = unsafe { std::slice::from_raw_parts(at as *const u8, 14) };
    match b {
        [0xe9, r0, r1, r2, r3, ..] => Some((at + 5).wrapping_add_signed(i32::from_le_bytes([*r0, *r1, *r2, *r3]) as isize)),
        [0xff, 0x25, 0, 0, 0, 0, rest @ ..] => Some(u64::from_le_bytes(rest.try_into().ok()?) as usize),
        _ => None,
    }
}

/// Whether the function at `at` starts with `entry` (at most 14 bytes), or
/// with another mod's hook over it ([`jump_target`]), which can be chained.
pub fn starts_as(at: usize, entry: &[u8]) -> bool {
    if !crate::title::readable(at, 14) {
        return false;
    }
    // SAFETY: 14 readable bytes, checked just above.
    unsafe { std::slice::from_raw_parts(at as *const u8, 14).starts_with(entry) || jump_target(at).is_some() }
}

/// Detours the function at `target` to `hook`; `original` gets a callable
/// copy of the function's start (the trampoline). `end` bounds the
/// instructions displaced (larp's meaning); a branch back into them from
/// the next 1 KB is looked for as well.
///
/// A function another mod has already hooked ([`jump_target`]) is chained:
/// `original` is that mod's hook, which goes on to the title's code. One
/// hooked by another mod while this looks at it is looked at again.
///
/// # Safety
/// `target` is the start of a function of the mapped title, readable for
/// 1 KB; `hook` has its signature.
pub unsafe fn detour_found(target: usize, end: usize, hook: usize, original: &AtomicUsize) -> Result<(), DetourError> {
    let mut tries = 0;
    loop {
        // SAFETY: by contract.
        match unsafe { try_detour(target, end, hook, original) } {
            Err(DetourError::Mismatch(_)) if tries < 5 => tries += 1,
            r => return r,
        }
    }
}

/// [`detour_found`], once: `Mismatch` when the function's first bytes
/// changed meanwhile.
///
/// # Safety
/// As [`detour_found`].
unsafe fn try_detour(target: usize, end: usize, hook: usize, original: &AtomicUsize) -> Result<(), DetourError> {
    // SAFETY: by contract the first bytes are readable.
    let before = unsafe { (target as *const [u8; 14]).read_unaligned() };
    // SAFETY: by contract the first bytes are code.
    if let Some(next) = unsafe { jump_target(target) } {
        let stub = stub_near(target)?;
        let mut code = [0xccu8; STUB];
        code[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
        code[6..14].copy_from_slice(&(hook as u64).to_le_bytes());
        // SAFETY: the stub is ours, fresh, writable and executable.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, STUB) };
        original.store(next, Ordering::Release);
        // SAFETY: by contract `target` is title code.
        return unsafe { jump_to(target, stub, &before) };
    }
    // SAFETY: by contract the first bytes are code.
    let first = unsafe { decode(target, (end - target).clamp(16, 0x60)) };
    let mut len = 0usize;
    for i in &first {
        if len >= 5 {
            break;
        }
        if is_branch(i) || i.is_ip_rel_memory_operand() {
            return Err(DetourError::OtherCode(target));
        }
        len += i.len();
    }
    if len < 5 {
        return Err(DetourError::OtherCode(target));
    }
    // A branch from the rest of the function into the displaced bytes.
    // SAFETY: by contract.
    let body = unsafe { decode(target, 0x400) };
    if body.iter().filter_map(near_target).any(|t| t > target as u64 && t < (target + len) as u64) {
        return Err(DetourError::OtherCode(target));
    }
    let stub = stub_near(target)?;
    // The stub: [jmp [rip+0]; hook] then the trampoline [displaced bytes; jmp [rip+0]; target+len].
    let mut code = [0xccu8; STUB];
    code[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    code[6..14].copy_from_slice(&(hook as u64).to_le_bytes());
    let tramp = 16;
    // SAFETY: by contract `len` bytes at `target` are readable.
    let displaced = unsafe { std::slice::from_raw_parts(target as *const u8, len) };
    code[tramp..tramp + len].copy_from_slice(displaced);
    let back = tramp + len;
    code[back..back + 6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    code[back + 6..back + 14].copy_from_slice(&((target + len) as u64).to_le_bytes());
    // SAFETY: the stub is ours, fresh, writable and executable.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, STUB) };
    original.store(stub + tramp, Ordering::Release);
    // SAFETY: by contract `target` is title code.
    unsafe { jump_to(target, stub, &before) }
}

/// Writes `jmp stub` over the start of `target`, if it still holds `before`.
///
/// # Safety
/// `target` is code; `stub` is within rel32 reach of it.
unsafe fn jump_to(target: usize, stub: usize, before: &[u8]) -> Result<(), DetourError> {
    let rel = (stub as i64 - (target as i64 + 5)) as i32;
    let mut jump = [0x90u8; 5];
    jump[0] = 0xe9;
    jump[1..5].copy_from_slice(&rel.to_le_bytes());
    // SAFETY: by contract `target` is title code; written with the other threads stopped.
    unsafe { write_stopped(target, &jump, Some(before)) }
}

/// Writes `bytes` at `at` with every other thread of the process suspended
/// and none of them executing inside the bytes. Allocates nothing while
/// threads are stopped (one of them may hold the heap's lock).
///
/// # Safety
/// `at` is code; the bytes are valid code there.
unsafe fn write_stopped(at: usize, bytes: &[u8], expected: Option<&[u8]>) -> Result<(), DetourError> {
    let ids = other_threads();
    let mut handles: Vec<HANDLE> = Vec::with_capacity(ids.len());
    for _ in 0..200 {
        handles.clear();
        let mut inside = false;
        for &id in &ids {
            // SAFETY: plain thread calls on a thread of our process.
            let h = unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT, 0, id) };
            if h.is_null() {
                continue;
            }
            // SAFETY: as above.
            if unsafe { SuspendThread(h) } == u32::MAX {
                // SAFETY: our handle.
                unsafe { CloseHandle(h) };
                continue;
            }
            handles.push(h);
            let mut ctx: CONTEXT = unsafe { std::mem::zeroed() };
            ctx.ContextFlags = CONTEXT_CONTROL_AMD64;
            // SAFETY: a suspended thread of ours; `ctx` is aligned by its type.
            if unsafe { GetThreadContext(h, &mut ctx) } != 0 && (at..at + bytes.len()).contains(&(ctx.Rip as usize)) {
                inside = true;
            }
        }
        if !inside {
            // A second mod might have claimed this call during startup.
            // SAFETY: the caller read these bytes before.
            if expected.is_some_and(|before| unsafe { std::slice::from_raw_parts(at as *const u8, before.len()) } != before) {
                resume(&handles);
                return Err(DetourError::Mismatch(at));
            }
            let mut old = 0u32;
            // SAFETY: the title's code page, made writable for the write only.
            let ok = unsafe { VirtualProtect(at as *const _, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } != 0;
            if ok {
                // SAFETY: writable now; no thread runs here.
                unsafe {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
                    VirtualProtect(at as *const _, bytes.len(), old, &mut old);
                    FlushInstructionCache(GetCurrentProcess(), at as *const _, bytes.len());
                }
            }
            resume(&handles);
            return if ok { Ok(()) } else { Err(DetourError::Protect(at)) };
        }
        resume(&handles);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Err(DetourError::Busy(at))
}

fn resume(handles: &[HANDLE]) {
    for &h in handles {
        // SAFETY: handles we opened and suspended.
        unsafe {
            ResumeThread(h);
            CloseHandle(h);
        }
    }
}

/// The ids of this process's threads other than the calling one.
fn other_threads() -> Vec<u32> {
    let mut out = Vec::new();
    // SAFETY: a snapshot of the system's threads; read and closed here.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let (pid, me) = (GetCurrentProcessId(), GetCurrentThreadId());
        let mut e: THREADENTRY32 = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snap, &mut e) != 0;
        while more {
            if e.th32OwnerProcessID == pid && e.th32ThreadID != me {
                out.push(e.th32ThreadID);
            }
            more = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[inline(never)]
    extern "C" fn add(a: u64, b: u64) -> u64 {
        std::hint::black_box(a.wrapping_mul(3).wrapping_add(b))
    }

    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn hooked(a: u64, b: u64) -> u64 {
        let f: extern "C" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
        f(a, b) + 1000
    }

    #[test]
    fn a_hooked_function_is_chained() {
        static FIRST: AtomicUsize = AtomicUsize::new(0);
        static SECOND: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn one() -> u64 {
            1
        }
        extern "C" fn plus_ten() -> u64 {
            let f: extern "C" fn() -> u64 = unsafe { std::mem::transmute(SECOND.load(Ordering::Acquire)) };
            f() + 10
        }
        // A function already hooked: `jmp [rip+0]; one`.
        let at = stub_near(one as *const () as usize).unwrap();
        let mut code = [0x90u8; STUB];
        code[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
        code[6..14].copy_from_slice(&(one as *const () as u64).to_le_bytes());
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, STUB) };
        let f: extern "C" fn() -> u64 = unsafe { std::mem::transmute(at) };
        unsafe { detour_found(at, at + 0x30, plus_ten as *const () as usize, &SECOND) }.unwrap();
        assert_eq!(f(), 11);
        // And our `jmp rel32` is chained the same way.
        assert!(unsafe { jump_target(at) }.is_some());
        assert!(starts_as(at, &[0x56, 0x57]), "hooked: whatever its own first bytes were");
        unsafe { detour_found(at, at + 0x30, one as *const () as usize, &FIRST) }.unwrap();
        assert_eq!(f(), 1);
    }

    #[test]
    fn a_start_is_known_by_its_bytes() {
        let code = [0x56u8, 0x57, 0x48, 0x83, 0xec, 0x38, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90];
        let at = code.as_ptr() as usize;
        assert!(starts_as(at, &code[..6]));
        assert!(!starts_as(at, &[0x55, 0x56]));
        assert!(!starts_as(0, &code[..6]));
    }

    #[test]
    fn code_changed_meanwhile_is_not_written_over() {
        let at = stub_near(a_start_is_known_by_its_bytes as *const () as usize).unwrap();
        // SAFETY: our own fresh stub.
        let now = unsafe { (at as *const [u8; 14]).read_unaligned() };
        let mut before = now;
        before[0] ^= 1;
        assert_eq!(unsafe { jump_to(at, at, &before) }, Err(DetourError::Mismatch(at)));
        assert_eq!(unsafe { (at as *const [u8; 14]).read_unaligned() }, now);
    }

    #[test]
    fn decode_refuses_a_jump_first() {
        // jmp rel8; nop...
        let code = [0xeb, 0x10, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90];
        let i = unsafe { decode(code.as_ptr() as usize, code.len()) };
        assert!(is_branch(&i[0]));
    }

    #[test]
    fn a_function_is_detoured_and_its_start_still_runs() {
        let f = add as *const () as usize;
        assert_eq!(add(2, 3), 9);
        match unsafe { detour_found(f, f + 0x30, hooked as *const () as usize, &ORIGINAL) } {
            Ok(()) => assert_eq!(std::hint::black_box(add as extern "C" fn(u64, u64) -> u64)(2, 3), 1009),
            // A compiler may start this function with something we refuse;
            // the refusal itself is the behaviour under test then.
            Err(DetourError::OtherCode(_)) => {}
            Err(e) => panic!("{e}"),
        }
    }
}
