# Slopcast

A radio mod: it adds your own stations to the game's in-car station menu. Songs play through the game's own audio engine, and the menu shows each station's logo, name, and the current song's title and artist.

Slopcast is a DLL for the LARP loader's `mods` folder. It finds every address it needs in your game exe by signature, so it doesn't depend on one exact build.

## What's here

| Path | What it is |
|---|---|
| `apps/slopcast` | The mod (`slopcast.dll`) |
| `apps/slopcast-setup` | The installer for the command line: checks a game exe, installs, verifies and removes the mod |
| `slopcast-studio` | Slopcast Studio, the app that installs the mod and makes station packs (Tauri; a workspace of its own) |
| `crates/slopcast-install` | Checking, installing and removing the mod, shared by the installer and Studio |
| `crates/radiopack` | The station pack format, shared by the mod and the studio |
| `crates/modsig` | Finds the mod's addresses in any build of the game exe |
| `docs/` | How the game's radio works, how the mod works, and what is still open |

## Build

```
cargo build --release
```

This gives `target/release/slopcast.dll` and `target/release/slopcast-setup.exe`. Then Studio, which carries that `slopcast.dll` inside it (build the mod first; `SLOPCAST_DLL` names another one):

```
cd slopcast-studio
cargo build --release
```

## Install

Open Slopcast Studio and go to **Game mod**. Studio finds the mods folder and the game exe through the VODKA launcher, checks that the mod can run on your exe, and installs it with one button. **Remove** undoes the install and leaves your stations in place.

Or from the command line, with `slopcast.dll` beside `slopcast-setup.exe`:

```
slopcast-setup check   <game exe>
slopcast-setup install <loader folder> <game exe>
```

The loader folder is the one with `vodka.exe` (or `larp.exe`). The game exe is only read. A copy of the mod already in the mods folder (put there by hand) is set aside under a name the loader skips, so only one copy runs. `slopcast-setup remove <loader folder>` undoes the install.

Station packs go in `mods\radio\`, one folder per station; Slopcast Studio writes them there. Settings go in `mods\slopcast.ini` as `SLOPCAST_*` lines; see [docs/RADIO.md](docs/RADIO.md).

## Music

Use only music you have the rights to. Station packs are made from your own files and are never shipped with the mod.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
