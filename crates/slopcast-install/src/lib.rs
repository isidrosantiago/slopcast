//! Installing the radio mod: shared by `slopcast-setup` (command line) and
//! Slopcast Studio (its Mod page).
//!
//! It never writes, renames or moves the game's exe. [`check`] reads the exe
//! and says whether every address the mod needs is found in it. [`install`]
//! writes `slopcast.dll` into a mods folder and keeps a record of what it
//! did; [`remove`] undoes exactly that record. Another copy of the mod
//! already in the folder (`slopcast.dll` or `slopcast.asi` put there by
//! hand: the loader loads every `.dll` and `.asi`, so two copies would both
//! run) is set aside under a name the loader skips, never deleted.
//!
//! The layout: the DLL directly in the mods folder (the loader loads only
//! what is at its top), everything else in the mod's own folder beside it:
//!
//! ```text
//! mods\slopcast.dll
//! mods\slopcast\radio\<station>\   the stations
//! mods\slopcast\slopcast.ini        settings, optional
//! mods\slopcast\slopcast.install.txt
//! ```
//!
//! An install keeps the stations and `slopcast.ini` of an older layout
//! (`mods\radio\`, `mods\slopcast.ini`) by moving them into that folder.

use std::path::{Path, PathBuf};

/// The installed file's name (as in docs/RADIO.md).
pub const DLL: &str = "slopcast.dll";
/// The record of an install, in the mod's folder.
pub const RECORD: &str = "slopcast.install.txt";
/// The mod's own folder in the mods folder.
pub const FOLDER: &str = "slopcast";
/// The stations' folder in the mod's folder.
const RADIO: &str = "radio";
/// Every name a copy of the mod may have in a mods folder.
const COPIES: [&str; 2] = ["slopcast.dll", "slopcast.asi"];
/// The parts the mod cannot run without (apps\slopcast\src\addr.rs CORE).
const CORE: [&str; 2] = ["base", "radio"];
/// The exe build the mod was tested on.
pub const TESTED_BUILD: u32 = 1794606036;

// ------------------------------------------------------------------ check

/// What [`check`] found in a game exe.
#[derive(Clone, Debug)]
pub struct Check {
    pub exe: PathBuf,
    /// The exe's build time stamp.
    pub timestamp: u32,
    pub found: usize,
    pub total: usize,
    /// Script natives in the exe.
    pub natives: usize,
    /// Found, but somewhere else than in the tested build (by signature).
    pub moved: usize,
    /// `name (part: group): why` for each address not found.
    pub missing: Vec<String>,
    /// Core parts the mod cannot run without that are not all found.
    pub refused: Vec<String>,
}

impl Check {
    /// Whether the mod can run on this exe.
    pub fn supported(&self) -> bool {
        self.refused.is_empty()
    }

    /// One line for the user.
    pub fn verdict(&self) -> String {
        if self.supported() {
            "Supported: the mod can run on this exe.".into()
        } else {
            format!("Not supported: the mod needs {} and they are not all in this exe. Nothing was changed.", self.refused.join(", "))
        }
    }

    /// The whole report, as `slopcast-setup check` prints it.
    pub fn report(&self) -> String {
        let mut out = vec![
            format!("Exe: {}", self.exe.display()),
            format!("Build time stamp: {} ({:#x}); tested build: {TESTED_BUILD}.", self.timestamp, self.timestamp),
            format!("Found {} of {} addresses ({} script natives in the exe).", self.found, self.total, self.natives),
        ];
        if self.moved > 0 {
            out.push(format!("{} of them sit elsewhere than in the tested build (found by signature).", self.moved));
        }
        out.extend(self.missing.iter().map(|m| format!("  not found: {m}")));
        out.push(self.verdict());
        out.join("\n")
    }
}

/// Reads the exe and resolves the mod's list in it. `Err` when the file is
/// not a game exe this mod knows; otherwise the report, supported or not.
pub fn check(exe: &Path) -> Result<Check, String> {
    let bytes = std::fs::read(exe).map_err(|e| format!("Cannot read {}: {e}", exe.display()))?;
    let image = modsig::Image::from_file(&bytes).map_err(|e| format!("{} is not a game exe this mod knows: {e}", exe.display()))?;
    if !image.sections.iter().any(|s| s.name == ".xbld") {
        return Err(format!("{} has no .xbld section: it is not the Xbox Series exe. Nothing was changed.", exe.display()));
    }
    let report = modsig::resolve_all(&image);
    let missing = report
        .entries
        .iter()
        .filter(|r| r.result.is_err())
        .map(|r| format!("{} (part: {}): {}", r.entry.name, r.entry.group, r.result.as_ref().err().map(ToString::to_string).unwrap_or_default()))
        .collect();
    Ok(Check {
        exe: exe.to_path_buf(),
        timestamp: report.timestamp,
        found: report.found(),
        total: report.entries.len(),
        natives: report.handlers,
        moved: report.entries.iter().filter(|r| r.result.as_ref().is_ok_and(|&v| v != r.entry.legacy)).count(),
        missing,
        refused: report.refused_groups().into_iter().filter(|g| CORE.contains(g)).map(str::to_owned).collect(),
    })
}

/// The game exe in a game folder: the largest `.exe` at its top (the title
/// is over 100 MB; anything beside it is a small tool).
pub fn find_exe(game_dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(game_dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .filter_map(|e| Some((e.metadata().ok()?.len(), e.path())))
        .max_by_key(|(len, _)| *len)
        .map(|(_, p)| p)
}

// ----------------------------------------------------------- mods folder

/// The mods folder of a loader folder: `mods` beside `vodka.exe` or
/// `larp.exe`, or `<root>\mods` for the `bin\larp.exe` layout.
pub fn mods_folder(loader: &Path) -> Result<PathBuf, String> {
    let loader = &std::path::absolute(loader).map_err(|e| format!("{}: {e}", loader.display()))?;
    if ["vodka.exe", "larp.exe"].iter().any(|x| loader.join(x).is_file()) || loader.join("bin").join("larp.exe").is_file() {
        Ok(loader.join("mods"))
    } else {
        Err(format!("{} holds no vodka.exe or larp.exe: not a loader folder. Nothing was changed.", loader.display()))
    }
}

/// The mod's folder: `mods\slopcast`.
pub fn home(mods: &Path) -> PathBuf {
    mods.join(FOLDER)
}

/// The stations' folder, as the mod reads it: `mods\slopcast\radio`; while
/// that holds no station and the older `mods\radio` does, that one.
pub fn radio_dir(mods: &Path) -> PathBuf {
    let new = home(mods).join(RADIO);
    let old = mods.join(RADIO);
    if !has_packs(&new) && has_packs(&old) { old } else { new }
}

fn has_packs(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|r| r.flatten().any(|e| e.path().join("station.json").is_file()))
}

/// Moves the stations and `slopcast.ini` of the older layout into the
/// mod's folder, when it has none of its own. Best effort: what does not
/// move stays where the mod still reads it.
fn move_old_layout(mods: &Path, done: &mut Vec<String>) {
    let home = home(mods);
    let (old, new) = (mods.join(RADIO), home.join(RADIO));
    if has_packs(&old) && !has_packs(&new) {
        let empty = std::fs::read_dir(&new).map_or(true, |mut r| r.next().is_none());
        if empty {
            let _ = std::fs::remove_dir(&new);
            match std::fs::rename(&old, &new) {
                Ok(()) => done.push(format!("Moved your stations from {} to {}", old.display(), new.display())),
                Err(e) => done.push(format!("Your stations stay in {} (the mod reads them there too): {e}", old.display())),
            }
        }
    }
    let (old, new) = (mods.join("slopcast.ini"), home.join("slopcast.ini"));
    if old.is_file() && !new.exists() && std::fs::rename(&old, &new).is_ok() {
        done.push(format!("Moved {} to {}", old.display(), new.display()));
    }
}

/// Deletes the stations (for an uninstall that asks for it): the folder
/// the mod reads them from. The player's original music is not there.
pub fn delete_stations(mods: &Path) -> Result<Vec<String>, String> {
    let radio = radio_dir(mods);
    if !radio.exists() {
        return Ok(vec![]);
    }
    std::fs::remove_dir_all(&radio).map_err(|e| format!("Cannot delete {}: {e}", radio.display()))?;
    let _ = std::fs::remove_dir(home(mods));
    Ok(vec![format!("Deleted the stations in {}", radio.display())])
}

// ----------------------------------------------------------------- state

/// The mod in a mods folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    NotInstalled,
    /// Installed by this installer; `current`: the same file as `ours`.
    Installed { current: bool },
    /// Copies of the mod this installer did not put there (its file names).
    Other { files: Vec<String> },
}

/// Where the mod stands in `mods`, against this package's DLL `ours`.
pub fn state(mods: &Path, ours: &[u8]) -> State {
    if let Some(file) = read_record(mods).as_deref().and_then(wrote)
        && let Ok(bytes) = std::fs::read(&file)
    {
        return State::Installed { current: bytes == ours };
    }
    let files: Vec<String> = COPIES.iter().filter(|n| mods.join(n).is_file()).map(|n| (*n).to_owned()).collect();
    if files.is_empty() { State::NotInstalled } else { State::Other { files } }
}

// ------------------------------------------------------- install, remove

/// Installs `ours` as `mods\slopcast.dll`, or brings an install up to date.
/// Returns what it did, one line each.
pub fn install(mods: &Path, ours: &[u8]) -> Result<Vec<String>, String> {
    let target = mods.join(DLL);
    let mut done = Vec::new();
    match state(mods, ours) {
        State::Installed { current: true } => {
            done.push(format!("Already installed and up to date: {}", target.display()));
            move_record_home(mods);
            move_old_layout(mods, &mut done);
            return Ok(done);
        }
        State::Installed { current: false } if read_record(mods).is_some_and(|r| wrote(&r) == Some(target.clone())) => {
            write_atomic(&target, ours)?;
            done.push(format!("Updated: {}", target.display()));
            move_record_home(mods);
            move_old_layout(mods, &mut done);
            return Ok(done);
        }
        _ => {}
    }
    // A record that no longer matches the folder (its file is gone, or an
    // older installer's): undo it first, then install afresh.
    if record_path(mods).is_some() {
        done.extend(remove(mods)?);
    }
    let mut record = Vec::new();
    let home = home(mods);
    for dir in [mods, home.as_path()] {
        if !dir.is_dir() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Cannot make {}: {e}", dir.display()))?;
            record.push(format!("made-folder\t{}", dir.display()));
        }
    }
    for name in COPIES {
        let path = mods.join(name);
        if !path.is_file() {
            continue;
        }
        // The same file as ours, under the installed name: take it over.
        if name == DLL && std::fs::read(&path).is_ok_and(|b| b == ours) {
            continue;
        }
        let aside = free_name(&home, &format!("{name}.before-slopcast-{}", stamp()));
        std::fs::rename(&path, &aside).map_err(|e| format!("Cannot set aside {}: {e}", path.display()))?;
        record.push(format!("set-aside\t{}\t{}", path.display(), aside.display()));
        done.push(format!("Set aside another copy of the mod: {} is now {}", path.display(), aside.display()));
    }
    write_atomic(&target, ours)?;
    record.push(format!("wrote\t{}", target.display()));
    std::fs::write(home.join(RECORD), record.join("\n") + "\n").map_err(|e| format!("Cannot write {RECORD}: {e}"))?;
    done.push(format!("Installed: {}", target.display()));
    move_old_layout(mods, &mut done);
    Ok(done)
}

/// Undoes the record in `mods`. Copies set aside at install stay set aside.
pub fn remove(mods: &Path) -> Result<Vec<String>, String> {
    let record = record_path(mods).ok_or_else(|| format!("No {RECORD} in {}: nothing of this installer's to remove.", home(mods).display()))?;
    let lines = read_record(mods).unwrap_or_default();
    let mut done = Vec::new();
    // Undo in reverse order.
    for parts in lines.iter().rev() {
        match parts.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["wrote", path] => {
                match std::fs::remove_file(path) {
                    Ok(()) => done.push(format!("Removed {path}")),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("Cannot remove {path}: {e}")),
                }
            }
            // An older installer's "kept": the file it replaced goes back.
            ["kept", path, backup] => {
                std::fs::rename(backup, path).map_err(|e| format!("Cannot put back {path}: {e}"))?;
                done.push(format!("Put back {path}"));
            }
            ["set-aside", _, aside] => done.push(format!("Left set aside: {aside}")),
            ["made-folder", _] => {}
            other => return Err(format!("Unknown line in {RECORD}: {other:?}. Nothing more was changed.")),
        }
    }
    std::fs::remove_file(&record).map_err(|e| format!("Cannot remove {RECORD}: {e}"))?;
    // A folder only if this installer made it and it is empty now (the mod's
    // folder before the mods folder).
    for parts in lines.iter().rev() {
        if let [m, path] = parts.as_slice()
            && m == "made-folder"
        {
            let _ = std::fs::remove_dir(path);
        }
    }
    done.push("The mod is removed. Station packs in the radio folder were left in place.".into());
    Ok(done)
}

/// The record: in the mod's folder, else where an older install kept it.
fn record_path(mods: &Path) -> Option<PathBuf> {
    [home(mods).join(RECORD), mods.join(RECORD)].into_iter().find(|p| p.is_file())
}

/// An older install's record, moved into the mod's folder.
fn move_record_home(mods: &Path) {
    let (old, new) = (mods.join(RECORD), home(mods).join(RECORD));
    if old.is_file() && !new.exists() && std::fs::create_dir_all(home(mods)).is_ok() {
        let _ = std::fs::rename(old, new);
    }
}

fn read_record(mods: &Path) -> Option<Vec<Vec<String>>> {
    let text = std::fs::read_to_string(record_path(mods)?).ok()?;
    Some(text.lines().filter(|l| !l.trim().is_empty()).map(|l| l.split('\t').map(str::to_owned).collect()).collect())
}

fn wrote(record: &[Vec<String>]) -> Option<PathBuf> {
    record.iter().find_map(|l| match l.as_slice() {
        [w, path] if w == "wrote" => Some(PathBuf::from(path)),
        _ => None,
    })
}

/// Writes beside the target under a name the loader skips, then puts it in
/// place, so a failed write never leaves half a DLL for the loader.
fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = target.with_extension("dll.part");
    std::fs::write(&part, bytes).map_err(|e| format!("Cannot write {}: {e}", part.display()))?;
    std::fs::rename(&part, target).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("Cannot put {} in place (is the game running?): {e}", target.display())
    })
}

fn free_name(dir: &Path, name: &str) -> PathBuf {
    let mut path = dir.join(name);
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("{name}-{n}"));
    }
    path
}

fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("slopcast-install-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn install_update_remove() {
        let mods = folder("fresh").join("mods");
        assert_eq!(state(&mods, b"v1"), State::NotInstalled);
        install(&mods, b"v1").unwrap();
        assert_eq!(state(&mods, b"v1"), State::Installed { current: true });
        assert_eq!(state(&mods, b"v2"), State::Installed { current: false });
        install(&mods, b"v2").unwrap();
        assert_eq!(std::fs::read(mods.join(DLL)).unwrap(), b"v2");
        remove(&mods).unwrap();
        assert!(!mods.exists(), "the folders it made, now empty, go");
    }

    #[test]
    fn the_older_layout_moves_into_the_mods_folder() {
        let mods = folder("layout-move");
        std::fs::create_dir_all(mods.join("radio/My Station")).unwrap();
        std::fs::write(mods.join("radio/My Station/station.json"), b"{}").unwrap();
        std::fs::write(mods.join("slopcast.ini"), b"SLOPCAST_X=1").unwrap();
        // An older install's record, beside the DLL.
        std::fs::write(mods.join(DLL), b"v1").unwrap();
        std::fs::write(mods.join(RECORD), format!("wrote\t{}\n", mods.join(DLL).display())).unwrap();
        assert_eq!(radio_dir(&mods), mods.join("radio"), "read where the stations are");
        assert_eq!(state(&mods, b"v2"), State::Installed { current: false });
        install(&mods, b"v2").unwrap();
        assert!(mods.join("slopcast/radio/My Station/station.json").is_file());
        assert!(!mods.join("radio").exists());
        assert!(mods.join("slopcast/slopcast.ini").is_file());
        assert!(mods.join("slopcast").join(RECORD).is_file() && !mods.join(RECORD).exists());
        assert_eq!(radio_dir(&mods), mods.join("slopcast/radio"));
        remove(&mods).unwrap();
        assert!(mods.join("slopcast/radio/My Station/station.json").is_file(), "the stations stay");
        delete_stations(&mods).unwrap();
        assert!(!mods.join("slopcast/radio").exists());
        assert!(mods.join("slopcast/slopcast.ini").is_file(), "the settings are not stations");
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn other_copies_are_set_aside_and_stay() {
        let mods = folder("other");
        std::fs::write(mods.join("slopcast.dll"), b"old").unwrap();
        std::fs::write(mods.join("slopcast.asi"), b"older").unwrap();
        std::fs::write(mods.join("other-mod.dll"), b"x").unwrap();
        assert_eq!(state(&mods, b"new"), State::Other { files: vec!["slopcast.dll".into(), "slopcast.asi".into()] });
        install(&mods, b"new").unwrap();
        assert_eq!(std::fs::read(mods.join(DLL)).unwrap(), b"new");
        assert!(!mods.join("slopcast.asi").exists());
        remove(&mods).unwrap();
        let left: Vec<String> = std::fs::read_dir(&mods).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(!left.iter().any(|n| n.ends_with(".dll") && n != "other-mod.dll" || n.ends_with(".asi")), "no copy the loader would load: {left:?}");
        let aside = std::fs::read_dir(mods.join(FOLDER)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".before-slopcast-")).count();
        assert_eq!(aside, 2, "set aside in the mod's folder");
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn identical_copy_is_taken_over() {
        let mods = folder("same");
        std::fs::write(mods.join(DLL), b"same").unwrap();
        install(&mods, b"same").unwrap();
        assert_eq!(std::fs::read_dir(&mods).unwrap().count(), 2, "the dll and the record, nothing set aside");
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn mods_folder_layouts() {
        let root = folder("layout");
        assert!(mods_folder(&root).is_err());
        std::fs::write(root.join("vodka.exe"), b"").unwrap();
        assert_eq!(mods_folder(&root).unwrap(), std::path::absolute(&root).unwrap().join("mods"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
