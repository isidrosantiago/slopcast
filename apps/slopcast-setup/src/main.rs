//! slopcast-setup: the radio mod's installer and checker.
//!
//! It never writes, renames or moves the game's exe. `check` reads the exe
//! and says whether every address the mod needs is found in it. `install`
//! copies `slopcast.asi` (beside this program) into a LARP folder's `mods`
//! folder, keeping a copy of any file it replaces and a record of what it
//! did; `remove` undoes exactly that record; `verify` compares the
//! installed file with this package's and checks the exe again.
//!
//! usage:
//!   slopcast-setup check   <game exe>
//!   slopcast-setup install <LARP folder> <game exe>
//!   slopcast-setup verify  <LARP folder> <game exe>
//!   slopcast-setup remove  <LARP folder>

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const DLL: &str = "slopcast.asi";
const RECORD: &str = "slopcast.install.txt";
/// The parts the mod cannot run without (apps\slopcast\src\addr.rs CORE).
const CORE: [&str; 2] = ["base", "radio"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["check", exe] => check(Path::new(exe)).map(|_| ()),
        ["install", larp, exe] => install(Path::new(larp), Path::new(exe)),
        ["verify", larp, exe] => verify(Path::new(larp), Path::new(exe)),
        ["remove", larp] => remove(Path::new(larp)),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage:
  slopcast-setup check   <game exe>
  slopcast-setup install <LARP folder> <game exe>
  slopcast-setup verify  <LARP folder> <game exe>
  slopcast-setup remove  <LARP folder>
The game exe is only read. Nothing outside the LARP folder's mods folder is written.";

/// Reads the exe and resolves the mod's list in it. Ok when every core
/// entry is found; the report is printed either way.
fn check(exe: &Path) -> Result<modsig::Report, String> {
    let bytes = std::fs::read(exe).map_err(|e| format!("Cannot read {}: {e}", exe.display()))?;
    let image = modsig::Image::from_file(&bytes).map_err(|e| format!("{} is not a game exe this mod knows: {e}", exe.display()))?;
    if !image.sections.iter().any(|s| s.name == ".xbld") {
        return Err(format!("{} has no .xbld section: it is not the Xbox Series exe. Nothing was changed.", exe.display()));
    }
    let report = modsig::resolve_all(&image);
    println!("Exe: {}", exe.display());
    println!("Build time stamp: {} ({:#x}); tested build: 1794606036.", report.timestamp, report.timestamp);
    println!("Found {} of {} addresses ({} script natives in the exe).", report.found(), report.entries.len(), report.handlers);
    let moved = report.entries.iter().filter(|r| r.result.as_ref().is_ok_and(|&v| v != r.entry.legacy)).count();
    if moved > 0 {
        println!("{moved} of them sit elsewhere than in the tested build (found by signature).");
    }
    for r in report.entries.iter().filter(|r| r.result.is_err()) {
        println!("  not found: {} (part: {}): {}", r.entry.name, r.entry.group, r.result.as_ref().err().map(ToString::to_string).unwrap_or_default());
    }
    let refused: Vec<&str> = report.refused_groups().into_iter().filter(|g| CORE.contains(g)).collect();
    if refused.is_empty() {
        println!("Supported: the mod can run on this exe.");
        Ok(report)
    } else {
        Err(format!("Not supported: the mod needs {} and they are not all in this exe. Nothing was changed.", refused.join(", ")))
    }
}

/// The folder that holds `larp.exe` (the given one or its `bin`), and the
/// mods folder to use: `<root>\mods` for the `Larp\bin\larp.exe` layout,
/// else `mods` beside larp.exe. Both are folders stock LARP reads.
fn mods_folder(larp: &Path) -> Result<PathBuf, String> {
    let larp = &std::path::absolute(larp).map_err(|e| format!("{}: {e}", larp.display()))?;
    if larp.join("bin").join("larp.exe").is_file() {
        Ok(larp.join("mods"))
    } else if larp.join("larp.exe").is_file() {
        Ok(larp.join("mods"))
    } else {
        Err(format!("{} holds no larp.exe (nor bin\\larp.exe): not a LARP folder. Nothing was changed.", larp.display()))
    }
}

fn package_dll() -> Result<PathBuf, String> {
    let here = std::env::current_exe().map_err(|e| e.to_string())?;
    let dll = here.parent().unwrap_or(Path::new(".")).join(DLL);
    if dll.is_file() { Ok(dll) } else { Err(format!("{} is missing beside this program.", dll.display())) }
}

fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{secs}")
}

fn install(larp: &Path, exe: &Path) -> Result<(), String> {
    check(exe)?;
    let mods = mods_folder(larp)?;
    let source = package_dll()?;
    if mods.join(RECORD).is_file() {
        return Err(format!("The mod is already installed in {} (see {RECORD}). Run remove first.", mods.display()));
    }
    let mut record = Vec::new();
    if !mods.is_dir() {
        std::fs::create_dir_all(&mods).map_err(|e| format!("Cannot make {}: {e}", mods.display()))?;
        record.push(format!("made-folder\t{}", mods.display()));
    }
    let target = mods.join(DLL);
    if target.exists() {
        let backup = mods.join(format!("{DLL}.before-slopcast-{}", stamp()));
        std::fs::rename(&target, &backup).map_err(|e| format!("Cannot keep the old {}: {e}", target.display()))?;
        record.push(format!("kept\t{}\t{}", target.display(), backup.display()));
    }
    std::fs::copy(&source, &target).map_err(|e| format!("Cannot copy {DLL}: {e}"))?;
    record.push(format!("wrote\t{}", target.display()));
    std::fs::write(mods.join(RECORD), record.join("\n") + "\n").map_err(|e| format!("Cannot write {RECORD}: {e}"))?;
    println!("Installed: {}", target.display());
    println!("To remove it: slopcast-setup remove \"{}\"", larp.display());
    Ok(())
}

fn verify(larp: &Path, exe: &Path) -> Result<(), String> {
    let mods = mods_folder(larp)?;
    let installed = std::fs::read(mods.join(DLL)).map_err(|e| format!("{} is not installed there: {e}", DLL))?;
    let ours = std::fs::read(package_dll()?).map_err(|e| e.to_string())?;
    if installed != ours {
        return Err(format!("{} differs from this package's copy.", mods.join(DLL).display()));
    }
    println!("Installed copy matches this package: {}", mods.join(DLL).display());
    check(exe).map(|_| ())
}

fn remove(larp: &Path) -> Result<(), String> {
    let mods = mods_folder(larp)?;
    let record = std::fs::read_to_string(mods.join(RECORD)).map_err(|_| format!("No {RECORD} in {}: nothing of this installer's to remove.", mods.display()))?;
    let lines: Vec<Vec<&str>> = record.lines().map(|l| l.split('\t').collect()).collect();
    // Undo in reverse order.
    for parts in lines.iter().rev() {
        match parts.as_slice() {
            ["wrote", path] => {
                std::fs::remove_file(path).map_err(|e| format!("Cannot remove {path}: {e}"))?;
                println!("Removed {path}");
            }
            ["kept", path, backup] => {
                std::fs::rename(backup, path).map_err(|e| format!("Cannot put back {path}: {e}"))?;
                println!("Put back {path}");
            }
            ["made-folder", _] => {}
            other => return Err(format!("Unknown line in {RECORD}: {other:?}. Nothing more was changed.")),
        }
    }
    std::fs::remove_file(mods.join(RECORD)).map_err(|e| format!("Cannot remove {RECORD}: {e}"))?;
    // The folder only if this installer made it and it is empty now (the
    // mod's own per-save folder stays: it is the player's data).
    for parts in &lines {
        if let ["made-folder", path] = parts.as_slice() {
            let _ = std::fs::remove_dir(path);
        }
    }
    println!("The mod is removed. Station packs in the radio folder were left in place.");
    Ok(())
}
