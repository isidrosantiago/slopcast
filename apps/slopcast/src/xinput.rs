//! The same DLL as `xinput1_4.dll` beside larp.exe, for a LARP build without
//! a mods folder (the owner's 2026-12-05 larp.exe imports XInputGetState and
//! XInputSetState from it; so does ours). Windows then loads this file at
//! larp's start; the seven XInput functions go on to System32's own
//! `xinput1_4.dll`. Loaded from a mods folder, these exports are unused.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

fn real(name: &[u8]) -> usize {
    static MODULE: OnceLock<usize> = OnceLock::new();
    let module = *MODULE.get_or_init(|| {
        let mut path = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        path.push_str(r"\System32\xinput1_4.dll");
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated path to the system's own DLL.
        unsafe { LoadLibraryW(wide.as_ptr()) as usize }
    });
    if module == 0 {
        return 0;
    }
    // SAFETY: a module handle and a NUL-terminated name.
    unsafe { GetProcAddress(module as _, name.as_ptr()) }.map_or(0, |f| f as usize)
}

const NOT_CONNECTED: u32 = 1167;

macro_rules! forward {
    ($name:ident, $cname:literal, ($($a:ident: $t:ty),*) -> $r:ty, $fail:expr) => {
        #[unsafe(no_mangle)]
        extern "system" fn $name($($a: $t),*) -> $r {
            static F: OnceLock<usize> = OnceLock::new();
            let f = *F.get_or_init(|| real($cname));
            if f == 0 {
                return $fail;
            }
            // SAFETY: the system's function of the same name and signature.
            let f: extern "system" fn($($t),*) -> $r = unsafe { std::mem::transmute(f) };
            f($($a),*)
        }
    };
}

forward!(XInputGetState, b"XInputGetState\0", (user: u32, state: *mut c_void) -> u32, NOT_CONNECTED);
forward!(XInputSetState, b"XInputSetState\0", (user: u32, vibration: *mut c_void) -> u32, NOT_CONNECTED);
forward!(XInputGetCapabilities, b"XInputGetCapabilities\0", (user: u32, flags: u32, caps: *mut c_void) -> u32, NOT_CONNECTED);
forward!(XInputEnable, b"XInputEnable\0", (enable: i32) -> (), ());
forward!(XInputGetBatteryInformation, b"XInputGetBatteryInformation\0", (user: u32, kind: u8, info: *mut c_void) -> u32, NOT_CONNECTED);
forward!(XInputGetKeystroke, b"XInputGetKeystroke\0", (user: u32, reserved: u32, key: *mut c_void) -> u32, NOT_CONNECTED);
forward!(XInputGetAudioDeviceIds, b"XInputGetAudioDeviceIds\0", (user: u32, render: *mut u16, render_n: *mut u32, capture: *mut u16, capture_n: *mut u32) -> u32, NOT_CONNECTED);
