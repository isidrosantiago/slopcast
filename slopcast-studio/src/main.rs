//! Slopcast Studio: makes radio station packs (crates/radiopack) for the
//! Slopcast radio mod, in the launcher's mods folder.
//!
//! The window (ui/) does what a browser does well: it decodes the user's
//! songs (MP3, AAC, OGG, FLAC, WAV) and turns them into WAV, reads their
//! tags, and crops the logo. This side finds the mods folder, lists and
//! loads stations, and writes them: a save goes to a staging folder first,
//! is checked with the mod's own checks, and only then replaces the
//! station's folder, so a failed save leaves the old station as it was.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod store;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{Manager, State};
use tauri::ipc::{InvokeBody, Request};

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
}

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

/// One file of a save, its bytes as the body; headers `x-token` and
/// `x-path` (the file's path in the pack: `logo.png` or `tracks/NN.wav`).
#[tauri::command]
fn write_file(app: State<'_, App>, request: Request<'_>) -> Reply<()> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("the file's bytes did not come as raw data".into()) };
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let token: u32 = header("x-token").and_then(|t| t.parse().ok()).ok_or("no save token")?;
    let path = header("x-path").ok_or("no file path")?;
    store::write(&staging(&app, token)?, &path, bytes)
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

fn radio_dir(app: &App) -> Reply<PathBuf> {
    store::find_mods(&app.settings).map(|m| m.radio_dir()).ok_or_else(|| "no mods folder: choose one first".into())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            let _ = std::fs::create_dir_all(&dir);
            app.manage(App { settings: dir.join("settings.json"), saves: Mutex::default() });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            choose_mods_dir,
            game_running,
            list_stations,
            load_station,
            delete_station,
            begin_save,
            write_file,
            keep_file,
            commit_save,
            cancel_save
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
