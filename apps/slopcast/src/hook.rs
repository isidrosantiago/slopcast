//! The mod's place on a script thread: the handler of PLAYER_PED_ID, which
//! the title's scripts call many times a frame, is detoured. Inside a call
//! of it we are on a script thread with the script's context, so natives
//! may be called there and the title's thread-local allocator is ours to
//! use. Each call runs the mod's tick (`addr::tick`, then `front.rs`
//! `dll_tick`).

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::addr::Addr;

const PLAYER_PED_ID: Addr = Addr(0x450_4480);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static IMAGE: AtomicUsize = AtomicUsize::new(0);

/// What a native handler is given: the argument cells, the result cells,
/// the number of argument cells.
#[repr(C)]
struct Context {
    args: *mut u64,
    results: *mut u64,
    argc: i32,
    reserved: u32,
}

/// Calls the native handler at `at` with `args`; its four result cells.
///
/// # Safety
/// On a script thread of the title, inside a native call; `at` is a native
/// handler and `args` are what it takes.
pub(crate) unsafe fn call(at: usize, args: &[u64]) -> [u64; 4] {
    if at < 0x1_0000 {
        return [0; 4];
    }
    let mut cells = [0u64; 32];
    cells[..args.len()].copy_from_slice(args);
    let mut results = [0u64; 4];
    let mut context = Context { args: cells.as_mut_ptr(), results: results.as_mut_ptr(), argc: args.len() as i32, reserved: 0 };
    // SAFETY: by contract.
    let handler: extern "C" fn(*mut Context) = unsafe { std::mem::transmute(at) };
    handler(&mut context);
    results
}

/// In place of PLAYER_PED_ID's handler: the handler, then the mod's tick.
extern "C" fn player_ped_id(context: *mut Context) {
    let original = ORIGINAL.load(Ordering::Acquire);
    // SAFETY: the handler as it was (the detour's trampoline).
    let handler: extern "C" fn(*mut Context) = unsafe { std::mem::transmute(original) };
    handler(context);
    let _timed = crate::perf::SCRIPT.time();
    let image = IMAGE.load(Ordering::Relaxed);
    crate::perf::tick(image);
    crate::addr::tick(image, original);
}

/// Detours PLAYER_PED_ID in the title at `image`. Call after `addr::init`.
pub(crate) fn install(image: usize) -> Result<(), String> {
    IMAGE.store(image, Ordering::Relaxed);
    let at = image + PLAYER_PED_ID;
    if at == 0 {
        return Err("PLAYER_PED_ID was not found in this build".into());
    }
    // SAFETY: a native handler of this exact image; the displaced bytes are
    // found by decoding and refused if they hold or are the target of a
    // branch; the hook has the handler's signature; the other threads are
    // suspended while the bytes change (detour.rs).
    unsafe { crate::detour::detour_found(at, at + 0x30, player_ped_id as *const () as usize, &ORIGINAL) }
        .map_err(|e| format!("PLAYER_PED_ID at title+{PLAYER_PED_ID:#x} not detoured: {e}"))
}
