//! The DLL's start: settings, log, the title, the addresses, the hook.
//!
//! The DLL sits directly in the loader's mods folder (the loader loads only
//! the `.dll` and `.asi` files at its top); everything else of the mod's
//! lives in a folder of its own beside it, `mods\slopcast\`: the stations
//! (`radio\`), `slopcast.ini`, the log and the install record. An install
//! from before that folder keeps working: its `slopcast.ini` and `radio\`
//! beside the DLL are read when the folder has none.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Called from `DllMain`: the settings go into the environment now (the
/// mod's files read their switches there), the rest on a thread of its own.
pub fn attach(module: usize) {
    // One copy per process: a second (as slopcast.asi and as xinput1_4.dll
    // both) stays a plain XInput forwarder.
    let name: Vec<u16> = format!("Local\\slopcast-{}", std::process::id()).encode_utf16().chain(Some(0)).collect();
    // SAFETY: a named mutex of our own, kept for the process's life.
    let first = unsafe {
        let m = windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        !m.is_null() && windows_sys::Win32::Foundation::GetLastError() != windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS
    };
    if !first {
        return;
    }
    let _ = MODULE.set(module);
    let dll = dll_dir(module).unwrap_or_else(|| PathBuf::from("."));
    let dir = dll.join(FOLDER);
    let _ = std::fs::create_dir_all(&dir);
    apply_settings(&dir, &dll);
    let _ = std::thread::Builder::new().name("slopcast".into()).spawn(move || run(&dir));
}

/// The mod's own folder, beside the DLL.
const FOLDER: &str = "slopcast";

/// This DLL's module handle.
static MODULE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// This DLL's file.
pub fn dll_path() -> Option<PathBuf> {
    crate::title::image_path(*MODULE.get()?)
}

fn dll_dir(module: usize) -> Option<PathBuf> {
    crate::title::image_path(module).and_then(|p| p.parent().map(Path::to_path_buf))
}

/// The settings a fresh install needs, so the mod works with no
/// `slopcast.ini`: our stations shown in the radio menu by themselves, and
/// the logo the menu keeps loaded (Thrillbilly Mud Club's, drawn by no
/// other station) used as the template our stations' logos are drawn over,
/// with The Vault's as the fallback until a station's texture is made.
/// A line in the ini (or the environment) overrides each:
/// `SLOPCAST_SLOT_AUTO=0` leaves the stations to F11,
/// `SLOPCAST_LOGO_SWAP=off` turns the template off.
const DEFAULTS: [(&str, &str); 2] = [("SLOPCAST_SLOT_AUTO", "1"), ("SLOPCAST_LOGO_SWAP", "4565e7460cd71e92,718dc4e912037335")];

/// `slopcast.ini` in the mod's folder (else beside the DLL, where an older
/// install kept it): `NAME=value` lines for the mod's switches (`LARP_*`,
/// `SLOPCAST_*`; `#` starts a comment), over [`DEFAULTS`]. A name already
/// set in the environment keeps its value.
fn apply_settings(dir: &Path, dll: &Path) {
    // The mod's folder, for the stations (radio.rs).
    let mut pairs: Vec<(String, String)> = vec![("SLOPCAST_DIR".to_owned(), dir.to_string_lossy().into_owned())];
    pairs.extend(DEFAULTS.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())));
    let ini = [dir, dll].iter().map(|d| d.join("slopcast.ini")).find(|p| p.is_file());
    let _ = INI.set(ini.clone().unwrap_or_else(|| dir.join("slopcast.ini")));
    if let Some(text) = ini.and_then(|p| std::fs::read_to_string(p).ok()) {
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                if k.starts_with("LARP_") || k.starts_with("SLOPCAST_") {
                    pairs.retain(|(n, _)| n != k);
                    pairs.push((k.to_owned(), v.trim().to_owned()));
                }
            }
        }
    }
    for (k, v) in pairs {
        if std::env::var_os(&k).is_none() {
            // SAFETY: in DllMain, while the loader loads its mods on its main
            // thread and before it starts the title's threads.
            unsafe { std::env::set_var(k, v) };
        }
    }
}

/// Where the settings are read from at the next start.
static INI: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn ini_path() -> Option<&'static Path> {
    INI.get().map(PathBuf::as_path)
}

/// Where the research logs (`radio-*.log`) and the panel dumps go: the loader's
/// data folder when the environment names one (`LARP_DATA_DIR`: per test
/// run in our harness), else the mod's folder.
fn home(dir: &Path) -> PathBuf {
    std::env::var_os("LARP_DATA_DIR").map_or_else(|| dir.to_path_buf(), PathBuf::from)
}

/// Where the log is.
static LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn log_path() -> Option<&'static Path> {
    LOG.get().map(PathBuf::as_path)
}

/// The log goes in the mod's folder, where the README sends players: VODKA's
/// launcher always sets `LARP_DATA_DIR`, so [`home`] would put it out of
/// sight. That one is used when the mod's folder cannot be written.
fn init_log(dir: &Path) {
    let places = match std::env::var_os("SLOPCAST_LOG") {
        Some(p) => vec![PathBuf::from(p)],
        None => vec![dir.join("slopcast.log"), home(dir).join("slopcast.log")],
    };
    if let Some((path, file)) = places.into_iter().find_map(|p| std::fs::File::create(&p).ok().map(|f| (p, f))) {
        let _ = LOG.set(path);
        let _ = tracing_subscriber::fmt().with_writer(std::sync::Mutex::new(NoAccount(file))).with_ansi(false).with_target(true).try_init();
    }
}

/// The log's file: players post their logs, so the Windows account's name
/// is taken out of every path. Each write is one whole line of the log.
struct NoAccount<W>(W);

impl<W: std::io::Write> std::io::Write for NoAccount<W> {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        self.0.write_all(radiopack::account::without_account(&String::from_utf8_lossy(line)).as_bytes())?;
        Ok(line.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

fn run(dir: &Path) {
    init_log(dir);
    tracing::info!("slopcast {}: loaded", env!("CARGO_PKG_VERSION"));
    // On its own thread: it reads files, and the title does not wait.
    let _ = std::thread::Builder::new().name("slopcast about".into()).spawn(|| tracing::info!("pc: {}", crate::about::pc()));
    if !crate::radio::wanted() && !crate::radioprobe::wanted() && !crate::radiowheel::wanted() && !crate::radiometa::wanted() {
        tracing::info!("slopcast: off: no station pack in radio\\ and no SLOPCAST_SLOT, SLOPCAST_PROBE, SLOPCAST_WHEEL or SLOPCAST_META");
        return;
    }
    let started = Instant::now();
    // While the title is not there yet: their slots must be ready for it.
    crate::radio::read();
    let base = loop {
        if let Some(b) = crate::title::find() {
            break b;
        }
        if started.elapsed() > Duration::from_secs(600) {
            tracing::warn!("slopcast: no title image appeared in 10 minutes: off");
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let file = crate::title::image_path(base);
    tracing::info!("slopcast: the title is at {base:#x} after {} ms ({})", started.elapsed().as_millis(), file.as_deref().map_or("no file".into(), |f| f.display().to_string()));
    crate::addr::set_tick(dll_tick);
    if let Err(e) = crate::addr::init(base, file.as_deref(), true) {
        tracing::warn!("slopcast: off: {e}");
        return;
    }
    // First: the station build it detours runs once, early in the session.
    crate::radiometa::start(base, &crate::radio::numbers());
    // Next: the menu's layout is read once, early in the session.
    crate::radiowheel::start(base);
    // Shift+F11 is the probe's own while that is on.
    if !crate::radioprobe::wanted() {
        crate::radioview::start();
    }
    if let Ok(d) = std::env::var("SLOPCAST_PANEL_DUMP") {
        crate::overlay::dump_to(home(dir).join(d));
    }
    if crate::radio::wanted() {
        crate::radio::start(base, &home(dir));
    }
    if crate::radioprobe::wanted() {
        crate::radioprobe::start(base, &home(dir));
    }
    if let Err(e) = crate::hook::install(base) {
        tracing::warn!("slopcast: off: {e}");
        return;
    }
    tracing::info!("slopcast: on after {} ms; {}", started.elapsed().as_millis(), crate::addr::summary());
    crate::perf::report();
}

/// Each call of the hook (a script thread, inside a native call, hook.rs):
/// the world watch, then the radio's parts.
fn dll_tick(image: usize, original: usize) {
    crate::world::tick(image, original);
    crate::radioslot::tick(image);
    crate::radiologohook::tick(image);
    crate::radioengine::tick(image);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn the_log_does_not_name_the_account() {
        let mut log = NoAccount(Vec::new());
        let line = b"the title is at 0x1 (C:\\Users\\Ann Lee\\AppData\\x.dll)\n";
        assert_eq!(log.write(line).unwrap(), line.len());
        assert_eq!(log.0, b"the title is at 0x1 (C:\\Users\\<you>\\AppData\\x.dll)\n");
    }
}
