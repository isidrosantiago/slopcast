//! Finding the title in the process, its import slots, and patching method
//! tables, for a DLL that the loader gives nothing but a place in the
//! process (stock LARP's mods folder: LoadLibraryW before the title is
//! mapped, no export called, no API).

use windows_sys::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT};
use windows_sys::Win32::System::ProcessStatus::{EnumProcessModules, GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Reads `len` bytes at `at` if they are committed and readable.
pub fn readable(at: usize, len: usize) -> bool {
    if at < 0x1_0000 || at >> 47 != 0 {
        return false;
    }
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of our own address space.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
    n != 0 && info.State == MEM_COMMIT && info.Protect & 0x101 == 0 && at + len <= info.BaseAddress as usize + info.RegionSize
}

fn u16_at(at: usize) -> u16 {
    // SAFETY: callers check `readable` first.
    unsafe { (at as *const u16).read_unaligned() }
}

fn u32_at(at: usize) -> u32 {
    // SAFETY: callers check `readable` first.
    unsafe { (at as *const u32).read_unaligned() }
}

/// Whether the image at `base` is an Xbox title of at least 64 MB: a PE32+
/// with a section named `.xbld` (the console's build record). Not tied to
/// one build: the time stamp is not looked at.
pub fn is_title(base: usize) -> bool {
    if !readable(base, 0x400) || u16_at(base) != 0x5a4d {
        return false;
    }
    let pe = base + u32_at(base + 0x3c) as usize;
    if !readable(pe, 0x108) || u32_at(pe) != 0x4550 || u16_at(pe + 24) != 0x20b {
        return false;
    }
    let count = u16_at(pe + 6) as usize;
    let opt_size = u16_at(pe + 20) as usize;
    let size = u32_at(pe + 24 + 56) as usize;
    let table = pe + 24 + opt_size;
    if size < 64 << 20 || !readable(table, count * 40) {
        return false;
    }
    // SAFETY: checked readable.
    (0..count).any(|i| unsafe { std::slice::from_raw_parts((table + i * 40) as *const u8, 8) }.starts_with(b".xbld"))
}

/// The modules loaded in this process.
pub fn modules() -> Vec<usize> {
    let mut modules = vec![std::ptr::null_mut(); 1024];
    let mut needed = 0u32;
    // SAFETY: our own process; the buffer is ours.
    if unsafe { EnumProcessModules(GetCurrentProcess(), modules.as_mut_ptr(), (modules.len() * 8) as u32, &mut needed) } == 0 {
        return Vec::new();
    }
    modules.into_iter().take(needed as usize / 8).map(|m| m as usize).collect()
}

/// The title's base: a loaded module that is a title (larp loads its prepared
/// copy as a DLL), else any image-shaped allocation that is one.
pub fn find() -> Option<usize> {
    for m in modules() {
        let mut info: MODULEINFO = unsafe { std::mem::zeroed() };
        // SAFETY: a module handle of our process.
        if unsafe { GetModuleInformation(GetCurrentProcess(), m as _, &mut info, std::mem::size_of::<MODULEINFO>() as u32) } != 0
            && is_title(info.lpBaseOfDll as usize)
        {
            return Some(info.lpBaseOfDll as usize);
        }
    }
    // A loader that maps the title by hand: walk the allocations.
    let mut at = 0x1_0000usize;
    while at < 0x7fff_ffff_0000 {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of our own address space.
        if unsafe { VirtualQuery(at as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let base = info.BaseAddress as usize;
        if base == info.AllocationBase as usize && info.State == MEM_COMMIT && is_title(base) {
            return Some(base);
        }
        at = base + info.RegionSize.max(0x1000);
    }
    None
}

/// The file the module at `base` was loaded from (for the title under the
/// loader: its prepared copy in the cache, whose code is the exe's).
pub fn image_path(base: usize) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    let mut buf = vec![0u16; 32_768];
    // SAFETY: `base` is a module handle or the call fails; the buffer is ours.
    let n = unsafe { GetModuleFileNameW(base as _, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}
