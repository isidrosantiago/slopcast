# Slopcast

**[slopcast.isidrosantiago.dev](https://slopcast.isidrosantiago.dev)**

A radio mod: it adds your own stations to the game's in-car station menu. Songs play through the game's own audio engine, and the menu shows each station's logo, name, and the current song's title and artist.

Slopcast is a DLL for the mods folder of VODKA, the PC runtime the game runs in. It finds every address it needs in your game exe by signature, so it doesn't depend on one exact build. **Slopcast Studio**, the app that comes with it, installs the mod and makes the stations from your own music.

**Works together with ViceHook and VISE.** From 1.3.0 on, you can use Slopcast with either of them, whichever loads first. The one exception, from 1.5.0 on: a VISE script can't add a radio station of its own while Slopcast has stations in the game.

## Install

1. Download **`Slopcast-Studio-Setup-<version>.exe`** from [Releases](../../releases) and run it. No admin rights are needed. The setup isn't signed yet, so Windows may say "Windows protected your PC": choose **More info → Run anyway**.
2. Open **Slopcast Studio** from the desktop or the Start menu. The first time, it opens on **Game mod**: it has found VODKA's mods folder and your game exe through the VODKA launcher, and checked that the mod can run on that exe. With the game closed, click **Install**.
3. Make a station: a name, a picture, and some of your own songs (MP3, M4A, OGG, FLAC or WAV; over 30 minutes, not OGG). Then start the game, get in a car, and hold **Left arrow** for the station menu.

A message at the top left of the game says when your stations are on. **F11** hides them and brings them back.

**List or wheel.** **Shift+F11** opens a small window where you pick how the radio menu shows the stations: the game's own row, or every station in a ring. On the wheel, point with the right stick or the mouse, step with LB and RB, and scroll to change pages. A change shows the next time you open the radio menu.

Studio installs into `%LOCALAPPDATA%\Slopcast Studio\`. On its **Game mod** page, **Remove** takes the mod out of the game and leaves your stations in place.

**After Studio updates,** close the game, open **Game mod** and choose **Update**. Updating Studio alone doesn't change the mod in your game.

**Uninstalling** Studio from Windows' Apps settings asks whether to take the mod out of the game too (yes by default) and whether to delete your stations (no by default). Installing a newer setup over an older one asks neither and keeps both.

A picture can be a PNG, JPG or WebP of any size: Studio crops it to a square and scales it to 256 x 256, the size the game draws. The game reads stations and pictures when it starts, so restart it after saving.

### If something doesn't work

If your stations can't be shown, the message in the game says why. On Studio's **Game mod** page:

- **Report a problem** sends a report to the author, or saves it as a file.
- **Open log** opens the mod's log, `mods\slopcast\slopcast.log` in VODKA's folder (`%LOCALAPPDATA%\VODKA`). Up to 1.2.0 it was `%APPDATA%\app.skuza.vodka\data\slopcast.log`.

**What a report has in it:** what you write, your email if you give it, the log (it names your processor and graphics cards), the versions of Studio, the mod and VODKA, the names of your other mods, and your stations' names. It has no music and no pictures, and your Windows account's name is taken out of the paths. You can read all of it before you send it, and only the author sees it. To stop spam, the server keeps a scrambled code of your internet address for a day.

### Without Studio

`slopcast-setup-<version>.zip` on the same release page has the command-line installer and the mod. Unzip it, keep `slopcast.dll` beside `slopcast-setup.exe`, then:

```
slopcast-setup check   <game exe>
slopcast-setup install <VODKA folder> <game exe>
slopcast-setup verify  <VODKA folder> <game exe>
slopcast-setup remove  <VODKA folder>
```

The VODKA folder is the one with `vodka.exe` (usually `%LOCALAPPDATA%\VODKA`; a LARP folder with `larp.exe` works too). The game exe is only read. Station packs then go in `mods\slopcast\radio\`, one folder per station; see [docs/RADIO.md](docs/RADIO.md#station-packs-format-1).

### What goes where

The loader loads only the `.dll` and `.asi` files at the top of the mods folder, so `slopcast.dll` sits there and everything else of Slopcast's is in a folder of its own beside it:

```
mods\slopcast.dll
mods\slopcast\radio\<station>\     your stations; Slopcast Studio writes them here
mods\slopcast\slopcast.ini          settings as SLOPCAST_* lines, optional; see docs/RADIO.md
mods\slopcast\slopcast.log
mods\slopcast\slopcast.install.txt  the record of the install
```

A copy of the mod that was put in the mods folder by hand (`slopcast.dll` or `slopcast.asi`) is set aside when installing, into `mods\slopcast\` under a name the loader skips, so only one copy runs. It is never deleted.

Earlier builds kept stations in `mods\radio\` and settings in `mods\slopcast.ini`. Installing moves them into `mods\slopcast\`, and until then the mod still reads them where they are.

## What's here

| Path | What it is |
|---|---|
| `apps/slopcast` | The mod (`slopcast.dll`) |
| `apps/slopcast-setup` | The installer for the command line: checks a game exe, installs, verifies and removes the mod |
| `slopcast-studio` | Slopcast Studio, the app that installs the mod and makes station packs (Tauri; a workspace of its own), and its Windows setup (`installer.nsh`) |
| `report-worker` | Takes the problem reports Studio sends (Cloudflare Workers) and files them in a private repository |
| `crates/slopcast-install` | Checking, installing and removing the mod, shared by the installer and Studio |
| `crates/radiopack` | The station pack format, shared by the mod and Studio |
| `crates/modsig` | Finds the mod's addresses in any build of the game exe |
| `docs/` | How the game's radio works, how the mod works, and what is still open |

## Build

```
cargo build --release
```

This gives `target/release/slopcast.dll` and `target/release/slopcast-setup.exe`. Studio carries that `slopcast.dll` inside it, so build the mod first (`SLOPCAST_DLL` names another one). Studio and its setup need the Tauri CLI once (`cargo install tauri-cli --version "^2" --locked`):

```
cd slopcast-studio
cargo tauri build
```

This gives `slopcast-studio/target/release/slopcast-studio.exe` and the setup, `slopcast-studio/target/release/bundle/nsis/Slopcast Studio_<version>_x64-setup.exe`. `cargo build --release` there builds Studio alone, without the setup.

The tests are `cargo test` here and in `slopcast-studio`, and `node --test slopcast-studio/tests/media.test.mjs` for how Studio mixes surround songs down (Node 22 or newer).

### Updates

Studio looks for a newer version when it opens, using `latest.json` on the latest GitHub release, and offers to install it. Before it runs the new setup, it checks the setup's signature against the public key in `slopcast-studio/tauri.conf.json` (`plugins > updater > pubkey`). If that key is empty, the build doesn't look for updates.

The signing key is made once:

```
cargo tauri signer generate -w %USERPROFILE%\.tauri\slopcast.key
```

Put the contents of `slopcast.key.pub` in `pubkey`. Keep `slopcast.key` and its password private, and back them up: they can't be recovered, and without them no installed Studio will accept another update. `cargo tauri build` signs the setup when `TAURI_SIGNING_PRIVATE_KEY` (the key file's path or its contents) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` are set, and it fails if `pubkey` is set and they are not.

## Make a release

1. Set the version in `Cargo.toml` (`workspace.package`), `slopcast-studio/Cargo.toml` and `slopcast-studio/tauri.conf.json`.
2. Run the tests (see [Build](#build)), then build with `./release-build.ps1 -Setup` and the signing key set (see [Updates](#updates)). It builds the mod, then Studio and its setup, and leaves your Windows account's name out of them.
3. Rename the setup to `Slopcast-Studio-Setup-<version>.exe`, and zip `slopcast-setup.exe`, `slopcast.dll`, `README.md` and `LICENSE` as `slopcast-setup-v<version>.zip`.
4. In `slopcast-studio`, write the updater's file: `./latest-json.ps1 -Version <version> -NotesFile <notes>`.
5. Tag and publish: `git tag -a v<version> -m "Slopcast v<version>"`, `git push origin v<version>`, then `gh release create v<version> <setup> <zip> latest.json --title "Slopcast v<version>" --notes-file <notes>`. Installed copies of Studio offer the update once the release is published (not as a draft or prerelease).

## Music

Use only music you have the rights to. Station packs are made from your own files and are never shipped with the mod.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
