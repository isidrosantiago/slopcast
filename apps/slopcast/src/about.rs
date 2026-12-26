//! What the mod runs on, for the log: VODKA's version, the PC's processor
//! and graphics cards, and the other mods in the process.

use std::path::Path;

use windows_sys::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};

/// VODKA, the processor and the graphics cards, in one line.
pub fn pc() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut vodka = exe.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if let Some(v) = exe.parent().and_then(|d| std::fs::read_to_string(d.join("CHANGELOG.md")).ok()).as_deref().and_then(newest) {
        vodka.push_str(&format!(" {v}"));
    }
    if let Some(b) = std::fs::read(&exe).ok().as_deref().and_then(build_id) {
        vodka.push_str(&format!(" (build {b})"));
    }
    // Its data folder tells the editions apart (`app.….vodka-rdna`).
    if let Some(e) = std::env::var_os("LARP_DATA_DIR").as_deref().and_then(|d| edition(Path::new(d))) {
        vodka.push_str(&format!(", {e}"));
    }
    let cards = cards();
    format!("{vodka}; {}; {}", processor(), if cards.is_empty() { "no graphics card named".into() } else { cards.join(", ") })
}

/// The first version a changelog names: `## 0.9.2 - Title` gives `0.9.2`.
fn newest(changelog: &str) -> Option<&str> {
    changelog.lines().filter_map(|l| l.strip_prefix("## ")?.split_whitespace().next()).find(|v| v.starts_with(|c: char| c.is_ascii_digit()))
}

/// The build VODKA's exe carries: `VODKA-BUILD-ID:<build>;`.
fn build_id(exe: &[u8]) -> Option<&str> {
    const MARK: &[u8] = b"VODKA-BUILD-ID:";
    memchr::memmem::find_iter(exe, MARK).find_map(|i| {
        let rest = &exe[i + MARK.len()..];
        let id = &rest[..rest.iter().take(80).position(|&b| b == b';')?];
        (!id.is_empty() && id.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-')).then(|| std::str::from_utf8(id).ok())?
    })
}

/// The launcher's own name for the folder `data` is in; a folder the player
/// chose is not told.
fn edition(data: &Path) -> Option<String> {
    let name = data.parent()?.file_name()?.to_string_lossy().into_owned();
    name.starts_with("app.").then_some(name)
}

/// The processor's name, as it gives it itself.
fn processor() -> String {
    use std::arch::x86_64::__cpuid;
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return "unknown processor".into();
    }
    let bytes: Vec<u8> = (0x8000_0002..=0x8000_0004)
        .flat_map(|leaf| {
            let r = __cpuid(leaf);
            [r.eax, r.ebx, r.ecx, r.edx]
        })
        .flat_map(u32::to_le_bytes)
        .take_while(|&b| b != 0)
        .collect();
    String::from_utf8_lossy(&bytes).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The graphics cards Windows names, each once.
fn cards() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in 0..64 {
        let mut d: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        d.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        // SAFETY: fills `d`, whose size it is given.
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut d, 0) } == 0 {
            break;
        }
        let name = String::from_utf16_lossy(&d.DeviceString).trim_end_matches('\0').trim().to_owned();
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The other mods loaded in the process, by file name.
pub fn mods() -> String {
    let own = crate::front::dll_path().unwrap_or_default();
    let mut names: Vec<String> = crate::title::modules()
        .into_iter()
        .filter_map(crate::title::image_path)
        .filter(|p| is_mod(p, &own))
        .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    if names.is_empty() { "no others loaded".into() } else { format!("{} other(s) loaded: {}", names.len(), names.join(", ")) }
}

/// Whether the module at `path` is a mod other than ours (`own`): a `.asi`,
/// a file beside ours or in a `mods` or `plugins` folder, or one of the two
/// script hooks, which sit beside VODKA's exe.
fn is_mod(path: &Path, own: &Path) -> bool {
    let same = |a: &Path, b: &Path| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    let is = |name: Option<&std::ffi::OsStr>, any: &[&str]| name.is_some_and(|n| any.iter().any(|a| n.eq_ignore_ascii_case(a)));
    if same(path, own) {
        return false;
    }
    let Some(folder) = path.parent() else { return false };
    is(path.extension(), &["asi"])
        || is(path.file_name(), &["vise_core.dll", "ViceHook.dll"])
        || own.parent().is_some_and(|o| same(folder, o))
        || folder.components().any(|c| is(Some(c.as_os_str()), &["mods", "plugins"]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vodka_s_version_and_build_are_read() {
        assert_eq!(newest("# Changelog\n\n## Unreleased\n\n## 0.9.2 - Flat pacing\n\n## 0.9.1\n"), Some("0.9.2"));
        assert_eq!(newest("# Changelog\n"), None);
        assert_eq!(build_id(b"..VODKA-BUILD-ID:{}..VODKA-BUILD-ID:91e3-2026;.."), Some("91e3-2026"));
        assert_eq!(build_id(b"VODKA-BUILD-ID:"), None);
    }

    #[test]
    fn only_the_launcher_s_own_folder_is_told() {
        assert_eq!(edition(Path::new(r"C:\Users\ann\AppData\Roaming\app.x.vodka-rdna\data")).as_deref(), Some("app.x.vodka-rdna"));
        assert_eq!(edition(Path::new(r"D:\Ann's games\data")), None);
    }

    #[test]
    fn the_other_mods_are_told_from_the_rest() {
        let own = Path::new(r"C:\VODKA\mods\slopcast.dll");
        for (path, is) in [
            (r"C:\VODKA\mods\Slopcast.dll", false),
            (r"C:\VODKA\mods\recast.dll", true),
            (r"C:\VODKA\plugins\vise-menu.asi", true),
            (r"C:\VODKA\vise_core.dll", true),
            (r"D:\extra\thing.asi", true),
            (r"C:\VODKA\streamline\sl.common.dll", false),
            (r"C:\Windows\System32\kernel32.dll", false),
        ] {
            assert_eq!(is_mod(Path::new(path), own), is, "{path}");
        }
        // A mods folder of another name.
        assert!(is_mod(Path::new(r"D:\my stuff\recast.dll"), Path::new(r"D:\my stuff\slopcast.dll")));
    }

    #[test]
    #[ignore = "prints this PC's line"]
    fn this_pc() {
        println!("pc: {}\nmods: {}", pc(), mods());
    }
}
