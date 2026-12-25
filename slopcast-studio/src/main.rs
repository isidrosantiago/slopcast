//! Slopcast Studio: makes radio station packs (crates/radiopack) for the
//! Slopcast radio mod, in the launcher's mods folder.
//!
//! The window (ui/) does what a browser does well: it decodes the user's
//! songs (MP3, AAC, OGG, FLAC, WAV) and turns them into WAV, reads their
//! tags, and crops the logo. Long songs would take it gigabytes: this side
//! converts those (convert.rs). It also finds the mods folder, lists and
//! loads stations, and writes them: a save goes to a staging folder first,
//! is checked with the mod's own checks, and only then replaces the
//! station's folder, so a failed save leaves the old station as it was.
//!
//! The Mod page installs the mod itself (crates/slopcast-install): Studio
//! carries the mod's DLL (build.rs), checks the game exe the launcher names
//! and writes the DLL into the same mods folder the stations go to.
//!
//! Studio updates itself (tauri-plugin-updater): it reads `latest.json` on
//! the latest GitHub release, and installs a newer setup when the user asks,
//! once its signature checks against the key in tauri.conf.json. A build
//! with no key there (`plugins > updater > pubkey`) does not look.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod convert;
mod report;
mod store;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::ipc::{Channel, InvokeBody, Request};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::UpdaterExt;

type Reply<T> = Result<T, String>;

/// Saves in progress: token -> (staging folder, station folder it replaces).
#[derive(Default)]
struct Saves {
    next: u32,
    open: HashMap<u32, (PathBuf, Option<PathBuf>)>,
}

struct App {
    settings: PathBuf,
    saves: Mutex<Saves>,
    /// The last check of a game exe, with the exe's size and time it was
    /// made for: reading 100 MB again for every install is not needed.
    checked: Mutex<Option<Checked>>,
    /// Whether this build looks for updates: tauri.conf.json has a key.
    updates: bool,
}

/// A check, and the exe's path, size and time it is for.
type Checked = (PathBuf, u64, Option<std::time::SystemTime>, slopcast_install::Check);

/// The mod's DLL this Studio carries (build.rs).
#[cfg(has_mod)]
const MOD: Option<&[u8]> = Some(include_bytes!(env!("SLOPCAST_DLL_PATH")));
#[cfg(not(has_mod))]
const MOD: Option<&[u8]> = None;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    /// The mods folder and how it was found, if it was.
    mods: Option<store::Mods>,
    game_running: bool,
}

#[tauri::command]
fn bootstrap(app: State<'_, App>) -> Bootstrap {
    Bootstrap { mods: store::find_mods(&app.settings), game_running: store::game_running() }
}

#[tauri::command]
fn choose_mods_dir(app: State<'_, App>, path: String) -> Reply<store::Mods> {
    store::choose_mods(&app.settings, PathBuf::from(path))
}

#[tauri::command]
fn game_running() -> bool {
    store::game_running()
}

#[tauri::command]
fn list_stations(app: State<'_, App>) -> Reply<Vec<store::Summary>> {
    Ok(store::list(&radio_dir(&app)?))
}

#[tauri::command]
fn load_station(app: State<'_, App>, folder: String) -> Reply<store::Loaded> {
    store::load(&radio_dir(&app)?, &folder)
}

#[tauri::command]
fn set_station_enabled(app: State<'_, App>, folder: String, enabled: bool) -> Reply<()> {
    store::set_enabled(&radio_dir(&app)?, &folder, enabled)
}

#[tauri::command]
fn delete_station(app: State<'_, App>, folder: String) -> Reply<()> {
    store::delete(&radio_dir(&app)?, &folder)
}

/// Starts a save of the station called `name` (replacing `folder`, if it
/// is an existing one). Returns the token the files are sent with.
#[tauri::command]
fn begin_save(app: State<'_, App>, name: String, folder: Option<String>) -> Reply<u32> {
    let radio = radio_dir(&app)?;
    let (staging, replaces) = store::begin(&radio, &name, folder.as_deref())?;
    let mut saves = app.saves.lock().map_err(|_| "busy")?;
    saves.next += 1;
    let token = saves.next;
    saves.open.insert(token, (staging, replaces));
    Ok(token)
}

fn staging(app: &App, token: u32) -> Reply<PathBuf> {
    app.saves.lock().map_err(|_| "busy")?.open.get(&token).map(|(s, _)| s.clone()).ok_or_else(|| "this save is no longer open".into())
}

/// One piece of a file of a save, its bytes as the body; headers `x-token`,
/// `x-path` (the file's path in the pack: `logo.png` or `tracks/NN.wav`, or
/// `source.<ext>`, a song for `convert_song`) and `x-at` (where in the file
/// the piece goes: they come in order). In pieces because the whole body is
/// copied several times on the way here, on the window's own thread.
#[tauri::command(async)]
fn write_file(app: State<'_, App>, request: Request<'_>) -> Reply<()> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("the file's bytes did not come as raw data".into()) };
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let token: u32 = header("x-token").and_then(|t| t.parse().ok()).ok_or("no save token")?;
    let path = header("x-path").ok_or("no file path")?;
    let at: u64 = header("x-at").and_then(|t| t.parse().ok()).ok_or("no place in the file")?;
    store::write(&staging(&app, token)?, &path, at, bytes)
}

/// Turns the song sent as `from` (`source.<ext>`) into the save's `to`.
/// Returns its length in seconds.
#[tauri::command(async)]
fn convert_song(app: State<'_, App>, token: u32, from: String, to: String) -> Reply<f64> {
    store::convert(&staging(&app, token)?, &from, &to)
}

/// Copies a file the station already has (a kept song, the kept logo) into
/// the save, under its new path.
#[tauri::command]
fn keep_file(app: State<'_, App>, token: u32, from: String, to: String) -> Reply<()> {
    let replaces = app.saves.lock().map_err(|_| "busy")?.open.get(&token).and_then(|(_, r)| r.clone()).ok_or("no station to keep files from")?;
    store::keep(&replaces, &staging(&app, token)?, &from, &to)
}

/// Checks the save, measures its new songs' loudness and puts it in place
/// (off the window's thread: measuring takes a moment). Returns the
/// station's folder.
#[tauri::command(async)]
fn commit_save(app: State<'_, App>, token: u32, station: String) -> Reply<String> {
    let (staging, replaces) = app.saves.lock().map_err(|_| "busy")?.open.remove(&token).ok_or("this save is no longer open")?;
    store::commit(&radio_dir(&app)?, &staging, replaces.as_deref(), &station)
}

#[tauri::command]
fn cancel_save(app: State<'_, App>, token: u32) {
    if let Some((staging, _)) = app.saves.lock().ok().and_then(|mut s| s.open.remove(&token)) {
        let _ = std::fs::remove_dir_all(staging);
    }
}

// ------------------------------------------------------------- the mod

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModStatus {
    /// Whether this build of Studio carries the mod.
    packaged: bool,
    version: &'static str,
    /// "notInstalled", "installed", "outdated" (an install of another
    /// version), "other" (copies Studio did not put there), or "noMods".
    state: &'static str,
    files: Vec<String>,
    game: Option<store::GameExe>,
}

#[tauri::command]
fn mod_status(app: State<'_, App>) -> ModStatus {
    use slopcast_install::State as S;
    let (state, files) = match (store::find_mods(&app.settings), MOD) {
        (None, _) => ("noMods", vec![]),
        (Some(_), None) => ("notInstalled", vec![]),
        (Some(m), Some(ours)) => match slopcast_install::state(&m.dir, ours) {
            S::NotInstalled => ("notInstalled", vec![]),
            S::Installed { current: true } => ("installed", vec![]),
            S::Installed { current: false } => ("outdated", vec![]),
            S::Other { files } => ("other", files),
        },
    };
    ModStatus { packaged: MOD.is_some(), version: env!("CARGO_PKG_VERSION"), state, files, game: store::find_game_exe(&app.settings) }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GameCheck {
    exe: PathBuf,
    supported: bool,
    verdict: String,
    found: usize,
    total: usize,
    tested_build: bool,
    missing: Vec<String>,
}

/// Checks the game exe (`path`: a newly chosen one, remembered when it is a
/// game exe at all; else the one found before).
#[tauri::command(async)]
fn check_game(app: State<'_, App>, path: Option<String>) -> Reply<GameCheck> {
    let exe = match path {
        Some(p) => PathBuf::from(p),
        None => store::find_game_exe(&app.settings).ok_or("Studio could not find the game exe: choose it")?.path,
    };
    let c = checked(&app, &exe)?;
    if store::find_game_exe(&app.settings).is_none_or(|g| g.path != exe) {
        store::choose_game_exe(&app.settings, exe)?;
    }
    Ok(GameCheck {
        exe: c.exe.clone(),
        supported: c.supported(),
        verdict: c.verdict(),
        found: c.found,
        total: c.total,
        tested_build: c.timestamp == slopcast_install::TESTED_BUILD,
        missing: c.missing,
    })
}

/// The check of `exe`, from the last one when the file has not changed.
fn checked(app: &App, exe: &std::path::Path) -> Reply<slopcast_install::Check> {
    let meta = std::fs::metadata(exe).map_err(|e| format!("Cannot read {}: {e}", exe.display()))?;
    let key = (exe.to_path_buf(), meta.len(), meta.modified().ok());
    if let Some((p, l, m, c)) = app.checked.lock().map_err(|_| "busy")?.as_ref()
        && (p, *l, *m) == (&key.0, key.1, key.2)
    {
        return Ok(c.clone());
    }
    let c = slopcast_install::check(exe)?;
    *app.checked.lock().map_err(|_| "busy")? = Some((key.0, key.1, key.2, c.clone()));
    Ok(c)
}

/// Installs the mod Studio carries, or brings it up to date. Refused while
/// the game runs (its files are in use) or when the game exe does not pass.
#[tauri::command(async)]
fn install_mod(app: State<'_, App>) -> Reply<Vec<String>> {
    let ours = MOD.ok_or("This build of Studio carries no mod to install.")?;
    let mods = store::find_mods(&app.settings).ok_or("No mods folder: choose one in Settings first.")?;
    if store::game_running() {
        return Err("Close the game first: its mods are in use while it runs.".into());
    }
    let exe = store::find_game_exe(&app.settings).ok_or("Studio could not find the game exe: choose it first.")?;
    let c = checked(&app, &exe.path)?;
    if !c.supported() {
        return Err(c.verdict());
    }
    slopcast_install::install(&mods.dir, ours)
}

#[tauri::command(async)]
fn remove_mod(app: State<'_, App>) -> Reply<Vec<String>> {
    let mods = store::find_mods(&app.settings).ok_or("No mods folder.")?;
    if store::game_running() {
        return Err("Close the game first: its mods are in use while it runs.".into());
    }
    slopcast_install::remove(&mods.dir)
}

/// The mod's log, if it has written one.
#[tauri::command]
fn mod_log(app: State<'_, App>) -> Option<store::Log> {
    store::find_log(&store::find_mods(&app.settings)?.dir)
}

/// Opens the log in the program the player reads .log files with.
#[tauri::command]
fn open_log(app: State<'_, App>) -> Reply<()> {
    let mods = store::find_mods(&app.settings).ok_or("No mods folder.")?;
    let log = store::find_log(&mods.dir).ok_or("There is no log yet: start the game with the mod installed.")?;
    open(log.path.as_os_str())
}

/// The report's text, for the player to read before it is saved.
#[tauri::command(async)]
fn make_report(app: State<'_, App>, said: report::Said) -> Reply<String> {
    report_text(app, &said.checked()?)
}

/// Sends the report. An error is a sentence for the player.
#[tauri::command]
async fn send_report(app: State<'_, App>, said: report::Said) -> Reply<()> {
    let said = said.checked()?;
    let text = report_text(app, &said)?;
    report::send(&said, &text).await
}

fn report_text(app: State<'_, App>, said: &report::Said) -> Reply<String> {
    let status = mod_status(app.clone());
    let state = match status.state {
        "installed" => format!("{}, installed by this Studio", status.version),
        "outdated" => format!("installed by Studio, but not the one in this Studio ({})", status.version),
        "other" => format!("put there by hand ({})", status.files.join(", ")),
        _ => "not installed".into(),
    };
    Ok(report::make(said, store::find_mods(&app.settings).as_ref(), &state))
}

/// Saves the report in the Downloads folder and shows it there. Returns its
/// path.
#[tauri::command(async)]
fn save_report(handle: AppHandle, app: State<'_, App>, said: report::Said) -> Reply<PathBuf> {
    use std::os::windows::process::CommandExt;
    let name = format!("slopcast-report-{}.txt", said.code);
    let text = make_report(app, said)?;
    let path = handle.path().download_dir().map_err(|e| format!("Studio could not find your Downloads folder: {e}"))?.join(name);
    std::fs::write(&path, text).map_err(|e| format!("The report could not be saved in {}: {e}", path.display()))?;
    // Explorer reads its own command line: the quotes go inside the argument.
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    Ok(path)
}

/// Slopcast's page on GitHub, the only page Studio opens.
const REPO: &str = "https://github.com/isidrosantiago/slopcast";

#[tauri::command]
fn open_repo() -> Reply<()> {
    open(REPO.as_ref())
}

/// Opens a file or page as a double click would.
fn open(what: &std::ffi::OsStr) -> Reply<()> {
    std::process::Command::new("explorer.exe").arg(what).spawn().map(drop).map_err(|e| format!("Windows could not open it: {e}"))
}

// ------------------------------------------------------------- updates

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    /// This Studio's version.
    current: &'static str,
    /// Whether this build looks for updates at all.
    enabled: bool,
    /// A newer version on the latest release, and its notes.
    version: Option<String>,
    notes: Option<String>,
}

/// Looks for a newer Studio on the latest release.
#[tauri::command]
async fn check_update(handle: AppHandle, app: State<'_, App>) -> Reply<Update> {
    let mut reply = Update { current: env!("CARGO_PKG_VERSION"), enabled: app.updates, version: None, notes: None };
    if app.updates {
        let found = handle.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| format!("Studio could not look for updates: {e}"))?;
        if let Some(u) = found {
            reply.version = Some(u.version);
            reply.notes = u.body;
        }
    }
    Ok(reply)
}

/// Downloads the newer Studio, checks its signature and runs its setup,
/// which closes Studio (Windows' setups cannot replace a running exe).
/// `progress` gets the percent downloaded. Refused while a station is being
/// saved.
#[tauri::command]
async fn install_update(handle: AppHandle, app: State<'_, App>, progress: Channel<u32>) -> Reply<()> {
    if !app.updates {
        return Err("This build of Studio does not update itself.".into());
    }
    if !app.saves.lock().map_err(|_| "busy")?.open.is_empty() {
        return Err("A station is being saved: update when it is done.".into());
    }
    let update = handle.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| format!("Studio could not look for updates: {e}"))?;
    let Some(update) = update else { return Err("There is no newer Studio to install.".into()) };
    let mut got = 0u64;
    let mut last = u32::MAX;
    update
        .download_and_install(
            |chunk, total| {
                got += chunk as u64;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let pct = (got * 100 / total).min(100) as u32;
                    if pct != last {
                        last = pct;
                        let _ = progress.send(pct);
                    }
                }
            },
            || {},
        )
        .await
        .map_err(|e| format!("The update could not be installed: {e}"))
}

/// Whether tauri.conf.json names a key to check updates against.
fn updates_set_up(config: &tauri::Config) -> bool {
    config.plugins.0.get("updater").and_then(|u| u.get("pubkey")).and_then(|k| k.as_str()).is_some_and(|k| !k.trim().is_empty())
}

fn radio_dir(app: &App) -> Reply<PathBuf> {
    store::find_mods(&app.settings).map(|m| m.radio_dir()).ok_or_else(|| "no mods folder: choose one first".into())
}

/// Studio's settings file, where Tauri keeps it (`app_config_dir`:
/// the roaming app data folder, under tauri.conf.json's identifier).
fn settings_file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("app.slopcast.studio").join("settings.json"))
}

/// For the uninstaller (installer.nsh): `--remove-mod` takes out what
/// Studio installed, `--delete-stations` deletes the stations too. Exit
/// codes: 0 done (or nothing to do), 1 failed, 2 the game is running.
fn uninstall(args: &[String]) -> i32 {
    let Some(mods) = settings_file().and_then(|s| store::find_mods(&s)) else { return 0 };
    if store::game_running() {
        return 2;
    }
    let mut ok = true;
    if args.iter().any(|a| a == "--remove-mod") && matches!(slopcast_install::state(&mods.dir, &[]), slopcast_install::State::Installed { .. }) {
        ok &= slopcast_install::remove(&mods.dir).is_ok();
    }
    if args.iter().any(|a| a == "--delete-stations") {
        ok &= slopcast_install::delete_stations(&mods.dir).is_ok();
    }
    if ok { 0 } else { 1 }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--remove-mod" || a == "--delete-stations") {
        std::process::exit(uninstall(&args));
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            let _ = std::fs::create_dir_all(&dir);
            let updates = updates_set_up(app.config());
            if updates {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            app.manage(App { settings: dir.join("settings.json"), saves: Mutex::default(), checked: Mutex::default(), updates });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            choose_mods_dir,
            game_running,
            list_stations,
            load_station,
            set_station_enabled,
            delete_station,
            begin_save,
            write_file,
            convert_song,
            keep_file,
            commit_save,
            cancel_save,
            mod_status,
            check_game,
            install_mod,
            remove_mod,
            mod_log,
            open_log,
            open_repo,
            make_report,
            send_report,
            save_report,
            check_update,
            install_update
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
