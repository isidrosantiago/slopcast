//! The mods folder and the station packs in it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The mods folder and where it came from.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mods {
    pub dir: PathBuf,
    /// "chosen" (by the user here), "launcher" (VODKA's launcher settings)
    /// or "default" (VODKA's usual place).
    pub source: &'static str,
}

impl Mods {
    /// The stations' folder, as the mod reads it (`slopcast\radio` in the
    /// mods folder, or the older `radio` until an install moves it).
    pub fn radio_dir(&self) -> PathBuf {
        slopcast_install::radio_dir(&self.dir)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mods_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game_exe: Option<PathBuf>,
}

fn write_settings(path: &Path, s: &Settings) -> Result<(), String> {
    std::fs::write(path, serde_json::to_string_pretty(s).unwrap_or_default()).map_err(|e| format!("the choice cannot be saved: {e}"))
}

fn read_settings(path: &Path) -> Settings {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// The mods folder: the one chosen here, else the VODKA launcher's (its
/// extra mods folder, else `mods` beside vodka.exe), else VODKA's usual one.
pub fn find_mods(settings: &Path) -> Option<Mods> {
    if let Some(dir) = read_settings(settings).mods_dir.filter(|d| d.is_dir()) {
        return Some(Mods { dir, source: "chosen" });
    }
    if let Some(dir) = launcher_mods().filter(|d| d.is_dir()) {
        return Some(Mods { dir, source: "launcher" });
    }
    let local = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("VODKA").join("mods"));
    local.filter(|d| d.is_dir()).map(|dir| Mods { dir, source: "default" })
}

/// The VODKA launcher's settings file, as text.
fn launcher_config() -> Option<String> {
    let config = PathBuf::from(std::env::var_os("APPDATA")?).join("app.skuza.vodka").join("launcher-config.json");
    std::fs::read_to_string(config).ok()
}

/// The mods folder the VODKA launcher's settings name.
fn launcher_mods() -> Option<PathBuf> {
    mods_from_launcher_config(&launcher_config()?)
}

/// A path the launcher's settings name under `paths`.
fn launcher_path(text: &str, key: &str) -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()?;
    v.get("paths")?.get(key).and_then(|p| p.as_str()).filter(|p| !p.trim().is_empty()).map(PathBuf::from)
}

pub(crate) fn mods_from_launcher_config(text: &str) -> Option<PathBuf> {
    if let Some(extra) = launcher_path(text, "modsDir") {
        return Some(extra);
    }
    launcher_path(text, "larpExe")?.parent().map(|d| d.join("mods"))
}

/// The folder VODKA is in: its launcher's, else the one the mods folder is in.
pub fn loader_dir(mods: &Path) -> Option<PathBuf> {
    let exe = launcher_config().and_then(|t| launcher_path(&t, "larpExe")).filter(|p| p.is_file());
    exe.as_deref().and_then(Path::parent).or_else(|| mods.parent()).map(Path::to_path_buf)
}

/// The game exe and where it came from: "chosen" (here) or "launcher" (the
/// largest exe in the launcher's game folder).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameExe {
    pub path: PathBuf,
    pub source: &'static str,
}

pub fn find_game_exe(settings: &Path) -> Option<GameExe> {
    if let Some(path) = read_settings(settings).game_exe.filter(|p| p.is_file()) {
        return Some(GameExe { path, source: "chosen" });
    }
    let dir = launcher_path(&launcher_config()?, "gameDir")?;
    slopcast_install::find_exe(&dir).map(|path| GameExe { path, source: "launcher" })
}

/// The mod's log: its path, and when it was last written (Unix seconds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Log {
    pub path: PathBuf,
    pub written: u64,
}

/// The log of the mod's last run. The mod writes it in its own folder; up
/// to 1.2.0 it was in VODKA's data folder (as now, when the mod's folder
/// cannot be written). With both there, the newer one.
pub fn find_log(mods: &Path) -> Option<Log> {
    let data = launcher_config().and_then(|t| launcher_path(&t, "dataDir")).or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join("app.skuza.vodka").join("data")));
    newest_log(std::iter::once(slopcast_install::home(mods)).chain(data))
}

fn newest_log(folders: impl Iterator<Item = PathBuf>) -> Option<Log> {
    folders
        .filter_map(|d| {
            let path = d.join("slopcast.log");
            let meta = std::fs::metadata(&path).ok().filter(std::fs::Metadata::is_file)?;
            let written = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some(Log { path, written })
        })
        .max_by_key(|l| l.written)
}

/// Remembers `exe` as the game exe.
pub fn choose_game_exe(settings: &Path, exe: PathBuf) -> Result<GameExe, String> {
    write_settings(settings, &Settings { game_exe: Some(exe.clone()), ..read_settings(settings) })?;
    Ok(GameExe { path: exe, source: "chosen" })
}

/// Remembers `dir` as the mods folder.
pub fn choose_mods(settings: &Path, dir: PathBuf) -> Result<Mods, String> {
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    write_settings(settings, &Settings { mods_dir: Some(dir.clone()), ..read_settings(settings) })?;
    Ok(Mods { dir, source: "chosen" })
}

/// Whether the game (VODKA) is running: it reads stations only at start.
pub fn game_running() -> bool {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq vodka.exe", "/NH"])
        .creation_flags(NO_WINDOW)
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("vodka.exe"))
}

/// A station in the list.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub folder: String,
    pub name: String,
    pub tracks: usize,
    /// The logo as a data URL, if it reads.
    pub logo: Option<String>,
    /// Why the mod would leave it out (empty: it plays).
    pub problems: Vec<String>,
    /// Off: the mod leaves it out until it is turned on again.
    pub enabled: bool,
}

/// Every pack in the radio folder.
pub fn list(radio: &Path) -> Vec<Summary> {
    radiopack::load_all(radio)
        .into_iter()
        .map(|p| {
            let folder = p.folder();
            // A broken pack still shows its name when its json reads.
            let parsed: Option<radiopack::Station> = std::fs::read_to_string(p.dir.join(radiopack::FILE)).ok().and_then(|t| serde_json::from_str(t.strip_prefix('\u{feff}').unwrap_or(&t)).ok());
            let (name, tracks, logo, enabled) = match &parsed {
                Some(s) => (s.name.clone(), s.tracks.len(), s.logo.as_deref().and_then(|l| logo_url(&p.dir, l)), s.enabled),
                None => (folder.clone(), 0, None, true),
            };
            let problems = p.station.err().unwrap_or_default();
            Summary { folder, name, tracks, logo, problems, enabled }
        })
        .collect()
}

/// A station opened for editing.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Loaded {
    pub folder: String,
    pub station: serde_json::Value,
    pub logo: Option<String>,
    pub problems: Vec<String>,
}

pub fn load(radio: &Path, folder: &str) -> Result<Loaded, String> {
    let dir = station_dir(radio, folder)?;
    let text = std::fs::read_to_string(dir.join(radiopack::FILE)).map_err(|e| format!("{} cannot be read: {e}", radiopack::FILE))?;
    let station: serde_json::Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).map_err(|e| format!("{} cannot be read: {e}", radiopack::FILE))?;
    let logo = station.get("logo").and_then(|l| l.as_str()).and_then(|l| logo_url(&dir, l));
    let problems = radiopack::load(&dir).err().unwrap_or_default();
    Ok(Loaded { folder: folder.to_owned(), station, logo, problems })
}

pub fn delete(radio: &Path, folder: &str) -> Result<(), String> {
    let dir = station_dir(radio, folder)?;
    std::fs::remove_dir_all(&dir).map_err(|e| format!("{} cannot be deleted: {e}", dir.display()))
}

/// Turns a station on or off: only its `enabled` field changes, the rest
/// of its `station.json` is written back as it was.
pub fn set_enabled(radio: &Path, folder: &str, enabled: bool) -> Result<(), String> {
    let dir = station_dir(radio, folder)?;
    let file = dir.join(radiopack::FILE);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{} cannot be read: {e}", radiopack::FILE))?;
    let mut station: serde_json::Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).map_err(|e| format!("{} cannot be read: {e}", radiopack::FILE))?;
    let fields = station.as_object_mut().ok_or_else(|| format!("{} is not a station", radiopack::FILE))?;
    if enabled {
        fields.remove("enabled");
    } else {
        fields.insert("enabled".into(), false.into());
    }
    // Written beside it, then moved over it: a failed write leaves the old one.
    let temp = dir.join(".station.json.tmp");
    let out = serde_json::to_string_pretty(&station).unwrap_or_default() + "\n";
    std::fs::write(&temp, out).map_err(|e| format!("{} cannot be written: {e}", radiopack::FILE))?;
    std::fs::rename(&temp, &file).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("{} cannot be replaced (is it open?): {e}", radiopack::FILE)
    })
}

/// A station's folder in the radio folder, refusing names that leave it.
fn station_dir(radio: &Path, folder: &str) -> Result<PathBuf, String> {
    if folder.is_empty() || folder.starts_with('.') || folder.contains(['/', '\\', ':']) {
        return Err(format!("{folder:?} is not a station folder"));
    }
    let dir = radio.join(folder);
    if !dir.join(radiopack::FILE).is_file() {
        return Err(format!("{folder:?} is not a station (no {})", radiopack::FILE));
    }
    Ok(dir)
}

fn logo_url(dir: &Path, logo: &str) -> Option<String> {
    let bytes = std::fs::read(radiopack::path_of(dir, logo)?).ok()?;
    Some(format!("data:image/png;base64,{}", base64(&bytes)))
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// A folder name for a station called `name`: its name without the
/// characters Windows refuses, trimmed.
pub(crate) fn folder_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = cleaned.trim_matches(['.', ' ']).chars().take(60).collect::<String>();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    if cleaned.is_empty() || reserved.contains(&cleaned.to_ascii_uppercase().as_str()) { "Station".into() } else { cleaned }
}

/// Starts a save: a fresh staging folder in the radio folder. Returns it
/// and the existing station folder it replaces.
pub fn begin(radio: &Path, name: &str, folder: Option<&str>) -> Result<(PathBuf, Option<PathBuf>), String> {
    std::fs::create_dir_all(radio).map_err(|e| format!("{} cannot be made: {e}", radio.display()))?;
    let replaces = folder.map(|f| station_dir(radio, f)).transpose()?;
    let staging = radio.join(format!(".saving-{}", folder_name(name)));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(staging.join("tracks")).map_err(|e| format!("{} cannot be made: {e}", staging.display()))?;
    Ok((staging, replaces))
}

/// The kinds of song file Studio takes (`#add-songs` in ui/index.html).
const SONGS: [&str; 9] = ["mp3", "m4a", "mp4", "aac", "ogg", "opus", "flac", "wav", "webm"];

/// Whether `path` is a song on its way to being converted: gone before the
/// pack is put in place.
fn is_source(path: &str) -> bool {
    path.strip_prefix("source.").is_some_and(|ext| SONGS.contains(&ext))
}

/// Only the files a pack written here has, and a song to convert.
fn allowed(path: &str) -> Result<PathBuf, String> {
    let ok = path == "logo.png" || is_source(path) || (path.starts_with("tracks/") && path.ends_with(".wav") && path.len() <= 40 && !path[7..].contains(['/', '\\']));
    if !ok {
        return Err(format!("{path:?} is not a file of a station"));
    }
    radiopack::relative(path)
}

/// Writes `bytes` at `at` in the file: 0 starts it anew, else they go on
/// where it ends.
pub fn write(staging: &Path, path: &str, at: u64, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let to = staging.join(allowed(path)?);
    let fail = |e: std::io::Error| format!("{} cannot be written: {e}", to.display());
    if at == 0 {
        return std::fs::write(&to, bytes).map_err(fail);
    }
    let mut file = std::fs::OpenOptions::new().append(true).open(&to).map_err(fail)?;
    if file.metadata().map_err(fail)?.len() != at {
        return Err(format!("{} did not arrive whole", to.display()));
    }
    file.write_all(bytes).map_err(fail)
}

/// Converts the staged song `from` into the staged `to` (convert.rs), and
/// removes `from` either way. Returns the song's length in seconds.
pub fn convert(staging: &Path, from: &str, to: &str) -> Result<f64, String> {
    if !is_source(from) {
        return Err(format!("{from:?} is not a song to convert"));
    }
    let from = staging.join(allowed(from)?);
    let done = allowed(to).and_then(|to| crate::convert::to_wav(&from, &staging.join(to)));
    let _ = std::fs::remove_file(&from);
    done
}

pub fn keep(station: &Path, staging: &Path, from: &str, to: &str) -> Result<(), String> {
    let src = radiopack::path_of(station, from).ok_or_else(|| format!("{from:?} is not in the station"))?;
    let dst = staging.join(allowed(to)?);
    std::fs::copy(&src, &dst).map(|_| ()).map_err(|e| format!("{} cannot be copied: {e}", src.display()))
}

/// The hidden station objects already used: by the other packs, and by
/// the mod's ini station (`SLOPCAST_SLOT` in slopcast.ini).
fn taken_objects(radio: &Path, except: Option<&Path>) -> Vec<u32> {
    let mut taken: Vec<u32> = radiopack::load_all(radio)
        .into_iter()
        .filter(|p| except.is_none_or(|e| e != p.dir))
        .filter_map(|p| {
            let text = std::fs::read_to_string(p.dir.join(radiopack::FILE)).ok()?;
            serde_json::from_str::<radiopack::Station>(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()?.object()
        })
        .collect();
    // slopcast.ini in the mod's folder, or beside the DLL (older layout).
    let ini = radio.ancestors().skip(1).take(2).map(|d| d.join("slopcast.ini")).find(|i| i.is_file());
    if let Some(slot) = ini.and_then(|i| std::fs::read_to_string(i).ok()).and_then(|t| ini_slot(&t)) {
        taken.push(slot);
    }
    taken
}

/// The object of `SLOPCAST_SLOT=<object>,<from>` in slopcast.ini text.
pub(crate) fn ini_slot(text: &str) -> Option<u32> {
    let line = text.lines().map(str::trim).find(|l| l.starts_with("SLOPCAST_SLOT="))?;
    let value = line.split_once('=')?.1.split(',').next()?.trim().trim_start_matches("0x");
    u32::from_str_radix(value, 16).ok()
}

/// Measures the loudness of each track that comes without one (new songs,
/// and the songs of a station saved before Studio measured them), a few
/// at a time: the mod brings each song to the game's level with it
/// instead of reading the whole song when it tunes in. A file that does
/// not read is left without (the mod measures it, or reports it).
fn measure_loudness(staging: &Path, station: &mut radiopack::Station) {
    let mut todo: Vec<&mut radiopack::Track> = station.tracks.iter_mut().filter(|t| t.lufs.is_none()).collect();
    if todo.is_empty() {
        return;
    }
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let per = todo.len().div_ceil(threads);
    std::thread::scope(|s| {
        for chunk in todo.chunks_mut(per) {
            s.spawn(move || {
                for t in chunk.iter_mut() {
                    if let Some(path) = radiopack::path_of(staging, &t.file) {
                        t.lufs = radiopack::loudness::measure_file(&path).ok().flatten().map(radiopack::loudness::rounded);
                    }
                }
            });
        }
    });
}

/// Checks the staged pack with the mod's own checks, then puts it in
/// place: as the station it replaces, or under a new folder named after
/// it. Returns the folder's name.
pub fn commit(radio: &Path, staging: &Path, replaces: Option<&Path>, station: &str) -> Result<String, String> {
    let fail = |e: String| {
        let _ = std::fs::remove_dir_all(staging);
        Err(e)
    };
    let mut parsed = match radiopack::Station::parse(station) {
        Ok(s) => s,
        Err(p) => return fail(p.join("; ")),
    };
    // Its own hidden station object, kept from then on: adding another
    // station never moves this one to a different object.
    if parsed.object().is_none() {
        match radiopack::free_object(&taken_objects(radio, replaces)) {
            Some(o) => parsed.game.object = Some(radiopack::object_text(o)),
            None => return fail(format!("all {} station places are taken: delete a station first", radiopack::SAFE_OBJECTS.len())),
        }
    }
    measure_loudness(staging, &mut parsed);
    if let Err(e) = std::fs::write(staging.join(radiopack::FILE), parsed.to_json()) {
        return fail(format!("{} cannot be written: {e}", radiopack::FILE));
    }
    let missing = radiopack::missing_files(staging, &parsed);
    if !missing.is_empty() {
        return fail(missing.join("; "));
    }
    // The folder: the station's own when its name still gives it, else a
    // new one named after it (numbered if taken).
    let wanted = folder_name(&parsed.name);
    let keep_old = replaces.is_some_and(|r| r.file_name().is_some_and(|n| n.to_string_lossy() == wanted));
    let target = if keep_old {
        radio.join(&wanted)
    } else {
        let mut n = 1;
        let mut t = radio.join(&wanted);
        while t.exists() {
            n += 1;
            t = radio.join(format!("{wanted} ({n})"));
        }
        t
    };
    // The old folder aside, the new one in, then the old one removed.
    let aside = replaces.map(|r| radio.join(format!(".old-{}", r.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))));
    if let (Some(r), Some(a)) = (replaces, &aside) {
        let _ = std::fs::remove_dir_all(a);
        if let Err(e) = std::fs::rename(r, a) {
            return fail(format!("the station's folder cannot be replaced (is a file in it open?): {e}"));
        }
    }
    if let Err(e) = std::fs::rename(staging, &target) {
        if let (Some(r), Some(a)) = (replaces, &aside) {
            let _ = std::fs::rename(a, r);
        }
        return fail(format!("the station cannot be put in place: {e}"));
    }
    if let Some(a) = aside {
        let _ = std::fs::remove_dir_all(a);
    }
    Ok(target.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newer_log_is_the_one_shown() {
        let root = std::env::temp_dir().join(format!("slopcast-log-{}", std::process::id()));
        let (new, old) = (root.join("mods"), root.join("data"));
        std::fs::create_dir_all(&new).unwrap();
        std::fs::create_dir_all(&old).unwrap();
        let find = || newest_log([new.clone(), old.clone()].into_iter());
        assert_eq!(find(), None);
        let write = |dir: &Path, secs: u64| {
            let f = std::fs::File::create(dir.join("slopcast.log")).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
        };
        write(&old, 2_000);
        assert_eq!(find().unwrap().path, old.join("slopcast.log"));
        write(&new, 3_000);
        assert_eq!(find(), Some(Log { path: new.join("slopcast.log"), written: 3_000 }));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_launchers_mods_folder() {
        let cfg = r#"{"paths": {"larpExe": "C:\\VODKA\\vodka.exe", "modsDir": ""}}"#;
        assert_eq!(mods_from_launcher_config(cfg), Some(PathBuf::from("C:\\VODKA\\mods")));
        let extra = r#"{"paths": {"larpExe": "C:\\VODKA\\vodka.exe", "modsDir": "D:\\Mods"}}"#;
        assert_eq!(mods_from_launcher_config(extra), Some(PathBuf::from("D:\\Mods")));
        assert_eq!(mods_from_launcher_config("{}"), None);
        let game = r#"{"paths": {"gameDir": "D:\\Game", "larpExe": ""}}"#;
        assert_eq!(launcher_path(game, "gameDir"), Some(PathBuf::from("D:\\Game")));
        assert_eq!(launcher_path(game, "larpExe"), None);
    }

    #[test]
    fn folder_names_are_safe() {
        assert_eq!(folder_name("Slop FM"), "Slop FM");
        assert_eq!(folder_name("  Rock: 80s / 90s?  "), "Rock 80s 90s");
        assert_eq!(folder_name("..."), "Station");
        assert_eq!(folder_name("con"), "Station");
    }

    #[test]
    fn only_pack_files_are_written() {
        assert!(allowed("logo.png").is_ok());
        assert!(allowed("tracks/01.wav").is_ok());
        assert!(allowed("source.mp3").is_ok());
        for bad in ["source.exe", "source.", "source.mp3/x", "station.json", "../x.wav", "tracks/../../x.wav", "tracks/a/b.wav", "x.exe"] {
            assert!(allowed(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_file_comes_in_pieces_and_in_order() {
        let radio = std::env::temp_dir().join(format!("slopcast-studio-pieces-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&radio);
        let (staging, _) = begin(&radio, "Pieces", None).unwrap();
        write(&staging, "tracks/001.wav", 0, b"RI").unwrap();
        write(&staging, "tracks/001.wav", 2, b"FF").unwrap();
        assert!(write(&staging, "tracks/001.wav", 9, b"late").is_err());
        assert!(write(&staging, "tracks/002.wav", 4, b"no start").is_err());
        assert_eq!(std::fs::read(staging.join("tracks/001.wav")).unwrap(), b"RIFF");
        // Sent again from the start, it is a new file.
        write(&staging, "tracks/001.wav", 0, b"new").unwrap();
        assert_eq!(std::fs::read(staging.join("tracks/001.wav")).unwrap(), b"new");
        // A song that does not convert is not left in the pack.
        write(&staging, "source.mp3", 0, b"not a song").unwrap();
        assert!(convert(&staging, "source.mp3", "tracks/003.wav").is_err());
        assert!(!staging.join("source.mp3").exists() && !staging.join("tracks/003.wav").exists());
        assert!(convert(&staging, "tracks/001.wav", "tracks/003.wav").is_err());
        std::fs::remove_dir_all(&radio).unwrap();
    }

    #[test]
    fn the_ini_station_object_is_read() {
        assert_eq!(ini_slot("SLOPCAST_PLAY=1\nSLOPCAST_SLOT=29fa37df,fd094486\n"), Some(0x29fa_37df));
        assert_eq!(ini_slot("SLOPCAST_SLOT_AUTO=1\n"), None);
    }

    #[test]
    fn a_save_measures_the_songs_without_a_loudness() {
        let radio = std::env::temp_dir().join(format!("slopcast-studio-lufs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&radio);
        let (staging, _) = begin(&radio, "Loud", None).unwrap();
        // A second of a 997 Hz sine at half scale (about -6 LUFS).
        let data: Vec<u8> = (0..48_000).flat_map(|i| ((0.5 * (std::f64::consts::TAU * 997.0 * f64::from(i) / 48_000.0).sin() * 32767.0) as i16).to_le_bytes()).collect();
        let song = radiopack::wav::make(1, 1, 48_000, 16, &data);
        write(&staging, "tracks/001.wav", 0, &song).unwrap();
        write(&staging, "tracks/002.wav", 0, &song).unwrap();
        let json = r#"{"format":1,"name":"Loud","tracks":[{"file":"tracks/001.wav"},{"file":"tracks/002.wav","lufs":-20.0}]}"#;
        commit(&radio, &staging, None, json).unwrap();
        let s = radiopack::load(&radio.join("Loud")).unwrap();
        std::fs::remove_dir_all(&radio).unwrap();
        let measured = s.tracks[0].lufs.expect("measured");
        assert!((measured + 6.0).abs() < 0.3, "{measured}");
        assert_eq!(s.tracks[1].lufs, Some(-20.0), "a kept song's loudness is kept");
    }

    #[test]
    fn base64_matches() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn a_save_replaces_the_station_only_when_it_checks() {
        let radio = std::env::temp_dir().join(format!("slopcast-studio-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&radio);
        // A new station.
        let (staging, none) = begin(&radio, "My Station", None).unwrap();
        assert!(none.is_none());
        write(&staging, "tracks/01.wav", 0, b"RIFF").unwrap();
        let json = r#"{"format":1,"name":"My Station","tracks":[{"file":"tracks/01.wav","title":"A"}]}"#;
        assert_eq!(commit(&radio, &staging, None, json).unwrap(), "My Station");
        let first = radiopack::load(&radio.join("My Station")).unwrap().object();
        assert_eq!(first, Some(radiopack::SAFE_OBJECTS[0]), "a new station gets its own object");
        // A second station gets the next one; the first keeps its own.
        let (staging, _) = begin(&radio, "Other", None).unwrap();
        write(&staging, "tracks/01.wav", 0, b"RIFF").unwrap();
        commit(&radio, &staging, None, r#"{"format":1,"name":"Other","tracks":[{"file":"tracks/01.wav"}]}"#).unwrap();
        assert_eq!(radiopack::load(&radio.join("Other")).unwrap().object(), Some(radiopack::SAFE_OBJECTS[1]));
        delete(&radio, "Other").unwrap();
        // A failed save of it leaves it as it was.
        let (staging, old) = begin(&radio, "My Station", Some("My Station")).unwrap();
        let bad = r#"{"format":1,"name":"My Station","tracks":[{"file":"tracks/02.wav"}]}"#;
        assert!(commit(&radio, &staging, old.as_deref(), bad).unwrap_err().contains("missing"));
        assert!(radio.join("My Station/tracks/01.wav").is_file());
        // Renamed: a new folder, the old one gone, a kept song copied over.
        let (staging, old) = begin(&radio, "Renamed", Some("My Station")).unwrap();
        keep(old.as_deref().unwrap(), &staging, "tracks/01.wav", "tracks/01.wav").unwrap();
        let renamed = format!(r#"{{"format":1,"name":"Renamed","tracks":[{{"file":"tracks/01.wav"}}],"game":{{"object":"{:08x}"}}}}"#, first.unwrap());
        assert_eq!(commit(&radio, &staging, old.as_deref(), &renamed).unwrap(), "Renamed");
        assert_eq!(radiopack::load(&radio.join("Renamed")).unwrap().object(), first, "renaming keeps the object");
        assert!(!radio.join("My Station").exists());
        assert_eq!(list(&radio).len(), 1);
        // Off and on again: only the flag changes, the object stays.
        set_enabled(&radio, "Renamed", false).unwrap();
        assert!(!list(&radio)[0].enabled);
        let off = radiopack::load(&radio.join("Renamed")).unwrap();
        assert!(!off.enabled);
        assert_eq!(off.object(), first);
        set_enabled(&radio, "Renamed", true).unwrap();
        assert!(list(&radio)[0].enabled);
        assert!(!std::fs::read_to_string(radio.join("Renamed/station.json")).unwrap().contains("enabled"));
        assert!(set_enabled(&radio, "../Renamed", false).is_err());
        assert!(std::fs::read_dir(&radio).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with('.')), "no staging left");
        std::fs::remove_dir_all(&radio).unwrap();
    }
}
