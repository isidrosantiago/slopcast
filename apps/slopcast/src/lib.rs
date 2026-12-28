//! The radio mod as a DLL for a loader's mods folder. Stock LARP loads every
//! `.asi` and `.dll` in its `mods` folders with `LoadLibraryW` before it maps
//! the title, and gives a mod nothing else. This DLL starts a thread, waits
//! for the title, finds every address the mod uses in whatever exe the user
//! has (crates\modsig), detours one script native to get a place on a script
//! thread (hook.rs), and runs the radio from there.

mod about;
mod addr;
mod detour;
mod front;
mod hook;
mod notice;
mod overlay;
mod perf;
mod radio;
mod radioargs;
mod radiochunk;
mod radioengine;
mod radiologo;
mod radiolevel;
mod radiometa;
mod radiologohook;
mod radiometer;
mod radiomouse;
mod radioplay;
mod radioprobe;
mod radioslot;
mod radiotext;
mod radiotable;
mod radioview;
mod radiowatch;
mod radiowheel;
mod rbf;
mod title;
mod world;
mod xinput;

use std::ffi::c_void;

use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HINSTANCE, reason: u32, _: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        // SAFETY: our own module handle.
        unsafe { DisableThreadLibraryCalls(module) };
        front::attach(module as usize);
    }
    1
}
