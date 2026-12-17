# Radio stations: session of 2026-12-16

A record of everything found and built in this session, from a single working station that needed the research probe to user-made stations playing through the game's own audio engine. The two living references stay [RADIO.md](RADIO.md) (overview, setup, experiment log) and [RADIO-FEATURES.md](RADIO-FEATURES.md) (detailed analysis with addresses and disassembly). Open work is in [RADIO-OPEN.md](RADIO-OPEN.md).

All RVAs (`t+0x…`) are for title build stamp `0x6af783d4`. Every one the mod uses is resolved by signature (modsig's `radio` group), so the RVAs here are keys and evidence, not hard-coded addresses.

---

## Contents

1. [Where it started and where it ended](#where-it-started-and-where-it-ended)
2. [Commits](#commits)
3. [Run log (runs 17 to 29)](#run-log-runs-17-to-29)
4. [Findings by area](#findings-by-area)
5. [What was built](#what-was-built)
6. [Installed state at the end of the session](#installed-state-at-the-end-of-the-session)
7. [Working notes and decisions](#working-notes-and-decisions)

---

## Where it started and where it ended

**Start of the session:**

- One station, `5a9bf03c`, with a logo of our own drawn for a borrowed key.
- The player's WAVs played through a separate WASAPI player, with the game's Media slider muted.
- It all depended on the research probe (`SLOPCAST_PROBE=1`), and on fixed RVAs.

**End of the session:**

- **User-made station packs** made with the new **Slopcast Studio** app (`slopcast-studio/`), as many as there are safe slots (54).
- Each station has its own logo, which stays after menu tab switches.
- Its name, song title and artist show under the logo like a base station's.
- Its songs play **through the game's own audio engine**: the game's volume sliders, muffling outside the car, ducking under dialogue and calls, and pause all apply.
- Base stations are untouched.
- No probe, and every address resolved by signature.

---

## Commits

| Step | What |
|---|---|
| 1 | The station stands alone (`radio.rs`), with no probe; addresses by signature; the research tools. |
| 2 | The station pack format (`crates/radiopack`); many stations on safe slots; logos for made-up keys (texture index). |
| 3 | **Slopcast Studio** (the creator app); each station keeps its own slot (`game.object`). |
| 4 | Station name, song title and artist in the station menu (`radiotext.rs`). |
| 5 | **Our stations play through the game's own audio engine** (`radioengine.rs`); logos stay after tab switches. |
| 6 | The old WASAPI player removed; the menu text follows the song being heard. |

---

## Run log (runs 17 to 29)

| Run | What was tested | Result |
|---|---|---|
| 17 | Stand-alone start, no probe | Works. Logo, player and auto-on started without the probe; F11 worked; a loaded save kept the station. |
| 18 | Addresses by signature | `497 of 497` entries resolved; no hard-coded address used. |
| 19 | Safe-object scan (read-only, live) | No string names for station ids. Of the 118 hidden objects, 54 have no specific references. `5a9bf03c` had 11 references (a poor choice). |
| 19b | Safe slot `29fa37df` | Works exactly like `5a9bf03c`. |
| 20 | 6 stations: legacy + 5 test packs | 28 stations in the menu, menu normal; sound, switching and panel fine. Made-up logo keys were blank until a live texture-index entry fixed them. |
| 21 | Feature map (subagent) + live scan | All 141 stations read live; base station names resolve. Ours had no name, and showed the hidden object's songs. |
| 22 | Text hooks A and B | Our station names showed; songs didn't. A crash after 9 minutes (see the crash section). |
| 23 | Counters | Our song labels were given 216 times and never read: the menu's exists check refused them. The streaming watch showed no drift. |
| 24 | Hook C on the exists check | **Name, title and artist under our stations.** |
| 25 | Vehicle / On Demand tab switch | Our logo vanished. Pointing the alias at a shown logo made AfroBank FM's vanish too. |
| 26 | In-engine audio research + live codec check | Radio is Opus. One stereo decoder per station track; the chain to it was found live. |
| 27 | Hook D with a test tone | **The game mixes our audio:** Media slider, muffling, ducking, pause and other cars all worked. |
| 28 | Our songs in the engine; logo request hook; volume | Songs play like a base station; logos stay after tab switches; the level settled at −1.9 dB. |
| 29 | Old player removed; text follows the heard song | Engine always on; the text changes with the heard song and holds during a pause. |

Two runs without a run number:

- **A picture freeze** (16:46): the game kept presenting frames. No crash was recorded, and no mod log line points at it. It was probably the display path (VODKA's frame generation or a focus change).
- **The audio device changed** (16:45): our old player recovered (`0x88890004`). Not relevant any more.

---

## Findings by area

### 1. Stand-alone start and addresses

- **What starts it:** `radio.rs` starts everything once the world has begun, whenever a station pack exists, or the legacy `SLOPCAST_SLOT` is set. The probe is research-only now.
- **How addresses are found:** every title address is an `Addr` key resolved by modsig. If any is missing in a build, the radio stays off and the log names what is missing.
- **The signature tests:** they need `MODSIG_EXE` pointing at VODKA's cached image (`%APPDATA%\app.skuza.vodka\cache\images\larp-image-b99f876b74d4a77f.dll`). The default exe path isn't on this PC, so without it the tests silently skip.
- **Entries added today: 35 in the `radio` group** (the resolver now finds 500+ entries), in six areas:
  - the owner;
  - the allocator;
  - the current-station native;
  - logo and texture functions;
  - the texture index;
  - the text and song natives, and the audio path. Details in RADIO-FEATURES.md.

### 2. Safe station objects

- **Names:** joaat of every string in the image and memory matched no station id. The ids aren't hashes of strings the game keeps.
- **References:** every 4-byte copy of each id was counted (917). Set aside: records, the sorted station list, name/logo entries, and general tables (64 KB blocks with 8 or more stations).
- **The 54 candidates:** flags 0x10, the same record shape as `5a9bf03c`, and no specific reference. They are now `radiopack::SAFE_OBJECTS`.
- **Limit:** only loaded data was seen, so "no reference" is strong evidence, not proof.
- **Beyond 54:** the owner's station-pointer array (`+0x40` to `+0x840`) has room for 256 pointers with 141 used. That is a lead for cloning new objects.

### 3. Station packs (format 1)

- **The crate:** `crates/radiopack` holds the types, the checks, the loader, and an RGBA PNG reader that scales logos to 256×256. It reads 8-bit images of every colour type, and 1-, 2- and 4-bit palette and grey images.
- **`station.json` fields:**
  - `format`, `name` and `tracks[].file` are required;
  - also: `logo`, `volume` (default 0.8), `order` (`in_order` / `shuffle`, a fixed shuffle), and `game.object`;
  - per track: `title`, `artist`, `seconds`, `gain_db` and `kind`.
- **Fields dropped at the user's request:** `description`, `genre`, `album` and `year`. Nothing in the game shows them.
- **Loading rules:**
  - unknown fields are ignored;
  - a newer format number is refused with a message;
  - paths can't leave the pack's folder;
  - folders starting with `.` are skipped (the app's saves in progress).

### 4. Many stations and their slots

- **One switch-on for all:** the name/logo array is grown by every station at once (the game's allocator), and every object is unhidden. Run 20 showed 28 stations, with the menu still normal.
- **Stable slots:**
  - each pack keeps its own object;
  - the app writes `game.object` on first save, avoiding other packs and the ini station;
  - the mod honours named objects before handing out free ones, so adding a station never moves another.

### 5. Logos for made-up keys

- **The gate:** the menu only asks for a logo whose key the texture lookup (`tex_find`, `t+0x4f66960` → `t+0x4f66ac0`) knows. Made-up keys never reached `image_from_key` (checked by reading the hook's own key counter in the game).
- **The texture index (tex_find's fast path):**
  - an on/off byte at `t+0x929df18`;
  - 4096 buckets by `key & 0xfff`, with u16 counts at `t+0x929df20` and array pointers at `t+0x929ff30`;
  - entries sorted by their low 41 bits (`key >> 23`); the bits above name the mip file and texinfo.
- **The alias:** each made-up key gets an entry copying the template logo's file and texinfo bits. The mod adds it again if the game rebuilds the index (a save load did that once).
- **Tab switches (run 25):** two keys on one texinfo broke the stream tick's per-key request bookkeeping. On tab teardown both entries released the slot; on rebuild the slot was never reloaded.
  - With a never-shown template (Thrillbilly), only ours vanished.
  - With AfroBank FM's texinfo, AfroBank's logo vanished too.
- **The fix (run 28):** detour the logo request `t+0x3e42300(key, flags)` and request our keys as the template's key. That gives one request entry, as for the old legacy station. `image_from_key` still draws each station's own texture for its own key.
  - The template stays Thrillbilly Mud Club (`0x4565e7460cd71e92`). Never point aliases at a shown station's logo.

### 6. Menu text: station name, song title, artist

- **All three are text labels** (32-bit hashes), turned into text through the game's loaded text files.
- **Name:** the name/logo entry's word 1. Ours is the hidden object's id, which has no game text, so our name is supplied for that id.
- **Song:** natives `0x2698153dbc2b0b9a` (title, `t+0x4bf3a10`) and `0x4561e0ba4d1ce9ca` (artist, `t+0x4bf39b0`) return `atStringHash("<text id>S")` / `"…A"` for the car's current song.
  - The text id comes from a `{start_ms, text_id}` timeline on the playing track.
  - `atStringHash` is joaat with lower-case folding (`t+0x4fc2180`, namespace 0).
- **Hooks:**
  - **A:** `t+0x15047c0`, label string → text (the names use it);
  - **B:** the two song natives, returning our per-track labels `pm_radio_<object>_<i>S` / `A` for the car our station plays on;
  - **C:** `t+0x375d280`, the direct text-by-hash lookup. The menu's "does this label exist" check (native `0x8ba6c1b45c849525`) runs before showing a song, and the songs' text comes through it.
  - All three read a sorted table published once: no locks, allocation or logging on the hot path. Markup characters are stripped.
- **Sync (run 29):** the song text follows the song being **heard**, not the wall clock. The feeder marks where in the ring each song starts, and the audio hook moves "playing" when it reads past that point. A pause holds it.

### 7. The crash of 2026-12-16 (probably not ours)

- **What happened:** after 9 minutes with 7 stations, `int3` at `t+0x43c5333`. A streaming memory total went negative after one batch subtracted 344 MiB; all our logo textures together are about 1.75 MiB.
- **The watch:** 24 minutes of heavy menu use with `streamwatch.py`. The total stayed between 39 and 82 MiB with no drift, and the shared slot's request counters stayed 0.
- **Since then:** no crash in any later session. No link to the mod was found.

### 8. The in-engine audio path

- **Codec:** radio music is **Opus**, decoded by VODKA's xapu implementation (`crates/larp-hle/src/modules/apu.rs`). Live, the Opus decoders went from 30 (radio off) to 45 (a base station) to 86 (ours), while XMA stayed at 20.
- **One stereo decoder per station track:** 48 kHz, 960 frames (20 ms) per call, interleaved float L,R.
- **The chain to it**, a 16-bit id rather than a pointer, which is why pointer searches failed:

  ```
  station object +0x20 track (class t+0x61da120)
    +0x340 sound handle {u32 gen, u16 idx & 0x7ff, u8 b} -> sound (t+0x65f9580)
       u16 children at +0xb4.. (same pool bucket) -> stream sound (t+0x65f9010)
          u16 children -> 2 channel sounds (t+0x65f7e20): +0x21c pcm source id, +0x21e channel
  pcm source = [t+0x9af29f8] + id * u32[t+0x9af2a04]   (class t+0x65f4e20)
     +0x60 = Opus decoder (class t+0x65f4730)
  sound = [[t+0xab73aa0] + bucket*0x8ad0 + 0x8ab8] + idx * u32[t+0xab73a88]
  ```

- **Hook D, `t+0x4e64b10`** (the decoder's output step):
  - our 20 ms is written into the decoder's own output buffer, `[t+0x9ae98a8] + 0x14000 + slot*0x1e00`;
  - the slot and byte count come from the stream table at `t+0x9ae8960 + 0x330 + stream*12`;
  - then the game's own code runs. Everything after that is the game's mixing.
- **Which decoders are ours:**
  - each script tick (every 50 ms), the walk above runs for our stations, with every class checked;
  - the current track's decoders are published as **feed**, the next track's and the second sound as **mute**;
  - the hook only compares pointers. A pre-loaded next track is silenced, so the hidden station's music never leaks.
- **The feeder:**
  - a thread keeps a two-second ring at 48 kHz (WAV of any rate, linear resampling);
  - tune-in starts at the live-broadcast position, then songs play back to back across the game's own track changes;
  - an empty ring gives silence.
- **Results (runs 27-29):** the game's sliders, muffling, ducking, pause and positional radios all apply. The decoder follows the game's track changes by itself.

### 9. Volume

Levels tried, relative to the song file (the game's mixer applies on top):

| # | Station volume | Song correction | Total | Heard |
|---|---|---|---|---|
| 1 | 0.8 (−1.9 dB) | −4.8 / −4.4 dB (old −16 dB target) | −6.7 / −6.3 dB | "a bit lower" |
| 2 | treated as 1.0 | 0 dB | 0 dB | "a bit loud" |
| 3 | 0.8 (−1.9 dB) | 0 dB | **−1.9 dB** | **OK (kept)** |

The engine's level is `station volume × song gain`. Slopcast Studio's loudness target is now −10 dB RMS, so songs are only turned down when very loud, and quiet ones are raised without clipping.

### 10. Community native names (gta6.gg/natives)

- **The site:** a community list of this game's natives with the same ids. It has 6,798 natives, 1,809 of them named (mostly matched from GTA V / RDR3), and no descriptions.
- **Matches with our findings:**
  - `0xFB9357464D7135EA` = `GET_RADIO_STATION_NAME` (our "station at index");
  - `0xAF1FE2180E9DF134` = `GET_NUM_UNLOCKED_RADIO_STATIONS`.
- **Useful others:** `IS_RADIO_RETUNING`, `DOES_PLAYER_VEH_HAVE_RADIO`, `SKIP_RADIO_FORWARD`, `GET_PLAYER_RADIO_STATION_INDEX`, and the audio mix group natives.
- **Not listed there:** our key natives (current station, song title/artist, label exists, station info).
- **Per-native pages:** `https://gta6.gg/natives/0x<ID>/`.

---

## What was built

**Mod (`apps/slopcast/src`):**

| File | Role |
|---|---|
| `radio.rs` | Reads packs (and the legacy ini station), assigns objects, checks every address, starts everything, F11. |
| `radioslot.rs` | Shows all stations in one switch (grown name/logo array, objects unhidden); auto-on; puts the state back after a reset. |
| `radiologohook.rs` | One texture per station; the texture-index aliases; the logo request remap; draws our textures. |
| `radiotext.rs` | Hooks A, B and C: name, title and artist. |
| `radioengine.rs` | Hook D, the decoder walk, the feeder ring, the song being heard. |
| `radioplay.rs` | Bookkeeping only: playlists, WAV decoding, live position, the current-station hook. |

**Shared crate:** `crates/radiopack`, the format, loader and PNG reader. 13 tests, including real Pillow-made PNGs.

**App:** `slopcast-studio/`, Tauri 2 with plain HTML/JS (no npm). Its own workspace, like `launcher/`.

- **Finding the mods folder:** from VODKA's `launcher-config.json` (`modsDir`, else `mods` next to `larpExe`), or one chosen by the user.
- **Songs:** decodes MP3/M4A/OGG/Opus/FLAC/WAV in WebView2; reads tags (ID3, FLAC/Vorbis/Opus comments, MP4), with "Artist - Title" file names as the fallback; sets a loudness gain.
- **Logos:** crops to 256×256.
- **Saving:** staged, checked with the mod's own checks, then swapped in, giving `game.object` on first save.
- **Status:** 6 tests. Built offline after a one-time download of three crates (`vswhom`, `vswhom-sys`, `winreg`). `pin-project-lite` 0.2.18 is yanked, so the lock file was seeded from the main workspace's.

**Read-only research tools (`apps/slopcast/tools/radio`):**

| Tool | Use |
|---|---|
| `gamemem.py` | Memory read helpers. |
| `stations.py`, `allrefs.py`, `classify.py`, `tables.py`, `names.py` | The safe-object scan (run 19). |
| `radiofeatures.py` | Every station live: id, flags, name text, records, unlocks, current track's title/artist. `--static-only` without the game. |
| `streamwatch.py` | Streaming memory totals and one mip slot over time (the crash watch). |
| `audiopath.py` | Decoders and streams; `--chain` prints each playing station's track → sound → pcm source → decoder. |
| `make_test_packs.py` | Test packs with coloured logos and tone tracks. |

The `dis` tool (`target/radio-tools/dis`, git-ignored) gained `sweep` and `calls` commands.

**Docs:** RADIO.md (updated through run 29), and RADIO-FEATURES.md (new, written mostly by subagents: the feature map, menu text, crash, in-engine audio, tab-switch logos, community names).

---

## Installed state at the end of the session

- **DLL:** `%LOCALAPPDATA%\VODKA\mods\slopcast.dll` = the build of step 6.
- **`mods\slopcast.ini`:**

  ```ini
  SLOPCAST_SLOT_AUTO=1
  SLOPCAST_PLAY_VOLUME=0.8
  SLOPCAST_LOGO_HOOK=1
  SLOPCAST_LOGO_SWAP=4565e7460cd71e92,718dc4e912037335
  SLOPCAST_LOGO_IMAGE=1
  ```

  - `SLOPCAST_SLOT` (the legacy station) was removed at the user's request.
  - `SLOPCAST_PLAY_VOLUME` only matters for a legacy ini station.
- **`mods\radio\`:** one pack, **Grand Theft Auto V**: 2 songs, object `1f512c01`, song gains 0 dB.
- **`mods\radio-legacy-backup\`:** the two WAVs of the old legacy station, moved out of `radio\` and not deleted.
- **Test packs:** the five were deleted.
- **App:** `slopcast-studio\target\release\slopcast-studio.exe`.

---

## Working notes and decisions

- **Builds:** `cargo build -p slopcast --release` (fat LTO, about 5–6 minutes). Copy the DLL only with the game (`vodka.exe`) closed.
- **Signature tests:** `MODSIG_EXE=<cached image> cargo test -p modsig --release --test exe`.
- **The app:** `cd slopcast-studio && cargo build --offline --release`.
- **Live reads:** the game's memory is read only with the read-only tools. The one live memory-write experiment of the session (one texture-index entry in run 20) was restored right after.
- **The user's decisions:**
  - a desktop app, not a web app, reading the launcher's mods folder;
  - copy music, don't move it;
  - minimal metadata;
  - the 54 safe slots for now;
  - audio through the game's own engine ("no loop arounds");
  - the old player removed;
  - the volume level;
  - the now-playing panel removed (the menu shows the info).
- **Legal and content:** the music must be the user's own and never shipped.
