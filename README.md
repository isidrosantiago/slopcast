# Slopcast

A radio mod: it adds your own stations to the game's in-car station menu. Songs play through the game's own audio engine, and the menu shows each station's logo, name, and the current song's title and artist.

Slopcast is a DLL for the LARP loader's `mods` folder. It finds every address it needs in your game exe by signature, so it doesn't depend on one exact build.

## What's here

| Path | What it is |
|---|---|
| `apps/slopcast` | The mod (`slopcast.dll`) |
| `apps/slopcast-setup` | The installer: checks a game exe, installs, verifies and removes the mod |
| `slopcast-studio` | Slopcast Studio, the app that makes station packs (Tauri; a workspace of its own) |
| `crates/radiopack` | The station pack format, shared by the mod and the studio |
| `crates/modsig` | Finds the mod's addresses in any build of the game exe |
| `docs/` | How the game's radio works, how the mod works, and what is still open |

## Build

```
cargo build --release
```

This gives `target/release/slopcast.dll` and `target/release/slopcast-setup.exe`. For the studio:

```
cd slopcast-studio
cargo build --release
```

## Install

Put `slopcast.dll` beside `slopcast-setup.exe`, renamed to `slopcast.asi`, then:

```
slopcast-setup check   <game exe>
slopcast-setup install <LARP folder> <game exe>
```

The game exe is only read. `slopcast-setup remove <LARP folder>` undoes the install.

Station packs go in `mods\radio\`, one folder per station; Slopcast Studio writes them there. Settings go in `mods\slopcast.ini` as `SLOPCAST_*` lines; see [docs/RADIO.md](docs/RADIO.md).

## Music

Use only music you have the rights to. Station packs are made from your own files and are never shipped with the mod.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
