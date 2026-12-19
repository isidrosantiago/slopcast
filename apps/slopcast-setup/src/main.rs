//! slopcast-setup: the radio mod's installer and checker, for the command
//! line (Slopcast Studio's Mod page does the same; both use
//! crates\slopcast-install).
//!
//! It never writes, renames or moves the game's exe. `check` reads the exe
//! and says whether every address the mod needs is found in it. `install`
//! copies `slopcast.dll` (beside this program) into a loader folder's `mods`
//! folder, setting aside any other copy of the mod and keeping a record of
//! what it did; `remove` undoes exactly that record; `verify` compares the
//! installed file with this package's and checks the exe again.
//!
//! usage:
//!   slopcast-setup check   <game exe>
//!   slopcast-setup install <loader folder> <game exe>
//!   slopcast-setup verify  <loader folder> <game exe>
//!   slopcast-setup remove  <loader folder>

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use slopcast_install::{self as setup, DLL, State};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["check", exe] => check(Path::new(exe)),
        ["install", loader, exe] => install(Path::new(loader), Path::new(exe)),
        ["verify", loader, exe] => verify(Path::new(loader), Path::new(exe)),
        ["remove", loader] => setup::mods_folder(Path::new(loader)).and_then(|m| setup::remove(&m)).map(print),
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
  slopcast-setup install <loader folder> <game exe>
  slopcast-setup verify  <loader folder> <game exe>
  slopcast-setup remove  <loader folder>
The loader folder is the one with vodka.exe (or larp.exe). The game exe is only
read. Nothing outside its mods folder is written.";

fn print(lines: Vec<String>) {
    for l in lines {
        println!("{l}");
    }
}

/// Prints the report; Ok when the mod can run on the exe.
fn check(exe: &Path) -> Result<(), String> {
    let c = setup::check(exe)?;
    println!("{}", c.report());
    if c.supported() { Ok(()) } else { Err("Nothing was changed.".into()) }
}

fn package_dll() -> Result<Vec<u8>, String> {
    let here = std::env::current_exe().map_err(|e| e.to_string())?;
    let dll: PathBuf = here.parent().unwrap_or(Path::new(".")).join(DLL);
    std::fs::read(&dll).map_err(|e| format!("{} is missing beside this program: {e}", dll.display()))
}

fn install(loader: &Path, exe: &Path) -> Result<(), String> {
    check(exe)?;
    let mods = setup::mods_folder(loader)?;
    print(setup::install(&mods, &package_dll()?)?);
    println!("To remove it: slopcast-setup remove \"{}\"", loader.display());
    Ok(())
}

fn verify(loader: &Path, exe: &Path) -> Result<(), String> {
    let mods = setup::mods_folder(loader)?;
    match setup::state(&mods, &package_dll()?) {
        State::Installed { current: true } => println!("Installed copy matches this package: {}", mods.join(DLL).display()),
        State::Installed { current: false } => return Err(format!("{} differs from this package's copy.", mods.join(DLL).display())),
        State::Other { files } => return Err(format!("{} in {} was not put there by this installer.", files.join(" and "), mods.display())),
        State::NotInstalled => return Err(format!("The mod is not installed in {}.", mods.display())),
    }
    check(exe)
}
