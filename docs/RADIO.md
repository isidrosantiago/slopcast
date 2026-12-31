# Slopcast: adding radio stations to the game

Research notes and implementation guide for Slopcast, the mod that adds new radio stations to the game VODKA runs.
This file covers everything learned so far, how the current code works, how to test it, and what is left to do.

**Status (2026-12-17): user-made stations (packs from Slopcast Studio) play through the game's own audio engine, with their own logo, name, song and artist in the station menu; every title address resolved by signature.**

The working build adds a 23rd station to the in-car station menu:

- All 22 original stations stay unchanged.
- The new station shows its own logo (Slopcast's, unless its pack brings one).
- Its songs (the player's own WAV files) play through the game's own audio engine, as a live broadcast: the game's volume sliders, muffling outside the car, ducking and pause apply as to any station.
- The station menu shows its own logo, name, and the current song's title and artist.

It starts from `radio.rs` whenever a station pack exists or `SLOPCAST_SLOT` is set. Since 2026-12-27 each of our stations is a station object of its own, which the game builds from metadata the mod hands it ([CUSTOM-SLOTS.md](CUSTOM-SLOTS.md)); no hidden station of the game's is used. What this file says about taking over hidden objects is how it worked up to 1.4.2. The research probe (`SLOPCAST_PROBE=1`) is optional and only for research (run 17). See [What is left to do](#what-is-left-to-do).

The code is this repository (`main`).

---

## Contents

1. [How the pieces fit](#how-the-pieces-fit)
2. [The working setup](#the-working-setup)
3. [Test workflow](#test-workflow)
4. [Findings: how the game's radio works](#findings-how-the-games-radio-works)
5. [The modules](#the-modules)
6. [Station packs (format 1)](#station-packs-format-1)
7. [All slopcast.ini radio switches](#all-slopcastini-radio-switches)
8. [Tools outside the DLL](#tools-outside-the-dll)
9. [Experiment log](#experiment-log)
10. [Ruled out and dead ends](#ruled-out-and-dead-ends)
11. [Risks and caveats](#risks-and-caveats)
12. [What is left to do](#what-is-left-to-do)
13. [Legal and content notes](#legal-and-content-notes)

---

## How the pieces fit

| Piece | What it is |
|---|---|
| VODKA | The PC runtime that runs the console build of the game. It is installed at `%LOCALAPPDATA%\VODKA\`. **It is not modified**: no VODKA file is changed. |
| The title | The game executable VODKA maps. It is RAGE-engine, and its code is addressed as `title+0xRVA`. The image base was `0x7ffa2bad0000` in every session, and `slopcast.log` logs it as "the title is at …". |
| Title build | PE time stamp **`0x6af783d4`**. Every RVA in this file belongs to that build. The texture code checks the stamp before calling anything. |
| Slopcast DLL | `apps/slopcast` builds `slopcast.dll`. Slopcast Studio's Game mod page (or `slopcast-setup`) installs it as `mods\slopcast.dll`, and it runs inside the game process. Its other files are in `mods\slopcast\`. The radio code is the `apps/slopcast/src/radio*.rs` files. |
| Slopcast Studio | `slopcast-studio/`: makes the station packs and installs the mod (it carries `slopcast.dll`). Players get it with a Windows setup; see the README. |
| Game memory model | The title uses a console address layout. Its own memory lives in **`0x1_0000_0000 .. 0x2_38c0_0000`**: about 1.1 GB of committed heap from `0x1_0020_0000`, then about 3.8 GB that VODKA reserves and commits on demand. Some title code keeps **32-bit pointer offsets**, so memory the title must use has to come from **its own allocator** (see [Allocator](#the-titles-allocator)). |
| Script natives | The game's scripts call native handlers by 64-bit id. `crates/modsig` finds every handler by id, because each handler writes its own id on its probe path. In the DLL, `modsig::natives::Natives::scan` gives id → handler RVA. |
| The DLL's script-thread tick | `front.rs` `dll_tick` runs on a game script thread, inside the mod's own PLAYER_PED_ID native hook (`hook.rs`). Anything that needs the title's thread-local allocator, or must run on a game thread, goes there. |

---

## The working setup

### Files

| Path | Purpose |
|---|---|
| `%LOCALAPPDATA%\VODKA\mods\slopcast.dll` | The DLL, installed by Studio or `slopcast-setup` (see [Test workflow](#test-workflow) for a build of your own) |
| `%LOCALAPPDATA%\VODKA\mods\slopcast\slopcast.install.txt` | The record of the install, which Remove undoes |
| `%LOCALAPPDATA%\VODKA\mods\slopcast\slopcast.log` | The mod's log |
| `%LOCALAPPDATA%\VODKA\mods\slopcast\slopcast.ini` | The switches (below); `mods\slopcast.ini` beside the DLL is read when this one is missing |
| `%LOCALAPPDATA%\VODKA\mods\slopcast\radio\` | The station packs; `mods\radio\` is read while this holds none (the older layout) |
| `apps/slopcast/assets/radio-logo-256.png` / `-512.png` | The built-in logo's source (near-black square, a green dripping microphone on air, "SLOPCAST") |
| `apps/slopcast/assets/radio-logo-256.rgba` | The logo as raw 256x256 RGBA rows, embedded in the DLL by `include_bytes!` |
| `%APPDATA%\app.skuza.vodka\data\` | VODKA's data folder (`LARP_DATA_DIR`, which its launcher always sets). All the `radio-*.log` files the switches produce are written here, and `slopcast.log` only when the mod's folder can't be written. Up to 1.2.0 `slopcast.log` was always here. |

### Working `slopcast.ini`

The ini is optional: the DLL has `SLOPCAST_SLOT_AUTO=1` and `SLOPCAST_LOGO_SWAP=4565e7460cd71e92,718dc4e912037335` built in (`front.rs`, `DEFAULTS`), so a fresh install with station packs in `mods\slopcast\radio\` needs no ini. A line in the ini overrides a default (`SLOPCAST_SLOT_AUTO=0`: stations only with F11; `SLOPCAST_LOGO_SWAP=off`: no template logo). The block below is the legacy ini station's setup; `SLOPCAST_LOGO_IMAGE` is no longer read.

```ini
SLOPCAST_SLOT=5a9bf03c,fd094486
SLOPCAST_SLOT_AUTO=1
SLOPCAST_PLAY=1
SLOPCAST_PLAY_VOLUME=0.8
SLOPCAST_LOGO_HOOK=1
SLOPCAST_LOGO_SWAP=4565e7460cd71e92,718dc4e912037335
SLOPCAST_LOGO_IMAGE=1
```

What each line does:

- **`SLOT`** adds a station whose id is made from the number `5a9bf03c` (up to 1.4.2 it unhid the game's hidden station of that id) and gives it a name/logo entry. The entry borrows **`fd094486`**'s logo key, which is Thrillbilly Mud Club's, a logo nobody else draws.
- **`SLOT_AUTO`** switches the slot on 15 s after the world loads, and keeps it on.
- **`PLAY`** plays the `.wav` files directly in the radio folder while that station is current, and mutes the game's Media volume meanwhile.
- **`LOGO_HOOK`, `LOGO_SWAP` and `LOGO_IMAGE`**:
  - draw our own logo texture wherever the menu asks for the donor's logo key;
  - fall back to The Vault's logo (`718dc4e912037335`) if our texture could not be made.

### Music file rules

- Only `.wav` files are read: 16- or 24-bit PCM, or 32-bit float, mono or stereo, any sample rate. Other files are ignored.
- Files play in byte-wise name order, which is case-sensitive. Prefix them with zero-padded numbers: `01 …`, `02 …`, `10 …`.
- The playlist is read when the game starts.
- The music must come from the player's own sources, for example their own GTA V copy exported with OpenIV or CodeWalker. None ships with the mod.

### Controls (PC defaults in this game)

| Key | Action |
|---|---|
| Hold **Left arrow** | Station menu, shown only while held. Releasing it closes the menu and keeps the chosen station. |
| Left held + **Q** / **Tab** | Next / previous station. The station changes on the press, not on release. |
| Left held + **Shift** | Radio off / on |
| **F** | Enter / exit car |
| **F11** | (mod) Hides our stations or shows them again; a message says which. Only while the game's window is in front. With the probe on and no station to play, it starts the probe's automatic run. |
| **Shift+F11** | (mod) Opens the window that picks the station list or the wheel (`radioview.rs`); from the menu's next opening. Not while the probe is on. |
| **Shift+F11** | (mod, probe on) Writes a manual MARK line into `radio-probe.log` |
| F5–F10 | **Reserved by VODKA**. F9 is the performance HUD and F10 the settings. Don't use them for the mod. |

---

## Test workflow

1. **Build:** `cargo build -p slopcast --release`.
   - This takes about 5–6 minutes, because the release profile uses `lto = "fat"`. The user chose to keep it that way.
   - It is much slower while the game is running.
   - Run the tests with `cargo test -p slopcast --release radio` (28 radio tests at the time of writing).
2. **Install, with the game closed** (process name `vodka`). Windows locks the DLL while the game runs. `slopcast-setup` in `target/release` installs the `slopcast.dll` beside it, and a second run updates it in place:
   ```bash
   EXE="<the game exe>"
   target/release/slopcast-setup.exe install "$LOCALAPPDATA/VODKA" "$EXE"
   target/release/slopcast-setup.exe verify  "$LOCALAPPDATA/VODKA" "$EXE"
   ```
   Copying the DLL over by hand (`cp target/release/slopcast.dll "$LOCALAPPDATA/VODKA/mods/"`) also works; Studio's Game mod page then shows an update until it is installed through Studio again.
3. **Edit `mods\slopcast\slopcast.ini`.** It is read only at game start, so a change needs a restart.
4. **In game:** load story mode, get in a car, wait about 20–30 s (searches and auto-on run after the world loads), then test.
5. **Read the logs**: `slopcast.log` in `mods\slopcast\`, then whichever `radio-*.log` the switches produce, in `LARP_DATA_DIR` (or `mods\slopcast\` when it isn't set).
6. **Don't save** during experiments that write game memory.

While the game is running, its memory can also be read from outside the process with the read-only tools in `target/radio-tools`. That is much faster than another in-game run.

---

## Findings: how the game's radio works

### Station ids

- Stations are **32-bit ids**, probably RAGE joaat hashes of internal names. Guessing names like `wktt` or `radio_wktt` matched nothing.
- `0` means "radio off".

**Menu (Q) order.** 22 playable stations, wrapping after 22:

```
#1  bd4f1e73   #2  ef31c3e4   #3  0d1d1def   #4  1e46dd6f   #5  2d31ab60   #6  cbecb4f9
#7  52d5c2c4   #8  cbca9aa8   #9  a7e557a1   #10 f7aa5da0   #11 c93a6878   #12 8aa15692
#13 acbc6409   #14 f3992334   #15 f2082835   #16 5869fb39   #17 e3d4f136   #18 a9a65866
#19 cbc02b72   #20 6c585bec   #21 89290e4e   #22 bd3ee99f
```

**Locked or not yet playable:**

| Id | What it is |
|---|---|
| `914c61b6` | Locked by flag bit 0x04. Its logo entry shows **"The Vault"**. |
| `fd094486` | Hidden by flag bit 0x10. Its logo is **"Thrillbilly Mud Club"**, probably the "one more later" station. |
| `5f4b26d5` | Not playable yet. |

That makes 25 stations in total, which matches the user's count: 22 in chapter 1, plus 2 hidden unlockables, plus 1 later.

### Natives

| Native id | Handler | What it does | Evidence |
|---|---|---|---|
| `0x383462bd52ad0e50` | `title+0x4bf40d0` | **Current station**: result[0] is the current station id. The game calls it constantly while the radio context is active. The audio player hooks it. | args log runs 3, 6, 10 |
| `0x334fa1e99a0a0520` | `title+0x4bf73e0` | **Station changed event**. arg2 points to a struct: u32 kind at +8 (8 = change, 3 = initial), u32 **station id at +0xC** (0 = off). | args log runs 3, 7 |
| `0xfb9357464d7135ea` | `title+0x4bf4a40` | **Station at menu index i**. It reads the owner's station object list. The menu script calls it for i = 0..(visible-1), twice each. | args log run 10 |
| `0x677ff584ddfb6ef5` | `title+0x4bf49f0` | **Station info by id**. It searches the name/logo array and copies out the entry, or a default `0xA4CB4487` if the id is not found. Called once per station per menu opening. | run 9 disassembly |
| `0xedfa1696dfaa29ef`, `0x24a8c3d71998ef09`, others at `title+0x4bf…` | | Other radio natives near the same handlers, not mapped. | probe runs |

Native ids in this game differ from GTA V's. For example, SET_VEHICLE_HANDBRAKE is `0x3b1668ef6e41ae51` here.
Do not plug in GTA V hashes.

### The radio owner object

`[title+0xab5cdf8]` is a global pointer to the **radio owner**. Its first qword points into the title image (a vtable, `title+0x61da110`).

| Offset | Contents |
|---|---|
| `+0x000` | vtable |
| `+0x008` | **name/logo array header**: u64 pointer, u16 count, u16 capacity (24/24 in the game). See below. |
| `+0x040` | **station object pointers**, 8 bytes each, in **menu order**: visible stations first, then locked and hidden ones |
| `+0x840` | u32 **count of station objects** (141) |
| `+0x878` | also 141 |
| `+0x964` | u32 **visible station count** (22) |

- `title+0x5335960(owner, i)` returns `[owner+0x40+i*8]` if `i < [owner+0x840]`, else 0.
- The station object list was **141** objects:
  - 0–21: the playable stations, in menu order;
  - 22: `914c61b6`;
  - 23–140: **118 hidden** objects, including `fd094486`.

### Station objects and records

- `object+0x360` points to the station's **record**.
- Record `+0` is a byte, 0x10 in every record seen.
- Record **`+1` is the flag byte**. As a u32 at `+1` it reads like `0xaaaaa0XX`.
- Record **`+8` is the station id**.
- `object+0x380` is another pointer (byte +1 & 3 is checked by `title+0x53357c0`).

**Visibility rule.** It was reproduced exactly, so the recount from the flags gave the stored 22:

```
visible = (flags & 0x0C) != 0x04  &&  (flags & 0x30) != 0x10
```

| Flag bit | Meaning |
|---|---|
| `0x04` | locked: story unlock (only `914c61b6`) |
| `0x10` | hidden: not a menu station (118 objects) |
| `0x01` / `0x02` | seen on hidden ones as `0x10` ×93, `0x12` ×14, `0x11` ×11. Meaning unknown, maybe station type. |

**The engine keeps the menu up to date by itself.**

- `title+0x245da9e` loops over all 141 objects, counts the visible ones, and compares the result with `[owner+0x964]`.
- When they differ, it **rebuilds** the menu order and updates the count.
- So clearing a flag bit is enough to add a station to the menu.
- Tested live:
  - clearing 0x04 on `914c61b6` gave 23 stations;
  - clearing 0x10 on `5a9bf03c` gave 23 stations.

**Hidden stations are complete stations with audio:**

- `5a9bf03c` plays a jazz playlist ("Modaji" by Dave Grusin, "Rotation" by Herb Alpert).
- One of `8f9989f8` / `c2faf71c` / `6ddccadf` / `347d22cd` played a **Flash FM** track.

Many hidden objects are probably scripted, interior or mission music sources that reuse station songs. Pick one the game does not use elsewhere for a permanent slot.

### Which hidden objects are safe to take over (run 19)

History: none is taken over any more. The 54 ids found here live on as the numbers packs carry in `game.object`.

Read-only scans of the running game (scripts in `apps/slopcast/tools/radio/`, run in this order: `stations.py` → `allrefs.py` → `classify.py` → `tables.py`):

- **Names:** hashing every string in the title's image and memory (joaat, as is and lower-case) named none of the 141 ids (`names.py`). The ids are not hashes of any string the game keeps.
- **References:** every 4-byte-aligned copy of each id in the title's range (917 in all). Set aside: each station's record, the sorted station list, name/logo entries (the id twice in a row), and **general tables** (64 KB blocks holding 8 or more different stations). What is left are specific references, probably world audio data (emitters, interiors).
- **`5a9bf03c` is a poor choice:** 11 specific references, the second most of any hidden object (`48548c26` has 14). It appears in mixed lists of hashes (`cc97486a 5a9bf03c 6e24e5b7 ec93b20b`) at three places, likely world audio objects set to play it.
- **Record shapes:** the last record word is 1 for 72 of the plain hidden objects (flags 0x10), like `5a9bf03c`; normal stations have 6 to 88. `29fa37df` has the same first two record references as `5a9bf03c`.
- **54 candidates** (flags 0x10, last word 1, no specific references):

  ```
  1f512c01 8d7f685c ae41bfee 29fa37df 6dea7657 6df05132 205d9826 d96e28f5 de617bde 231ee310
  ea9efcc7 7677d756 14397dfa 7ab72b91 c74b75f4 3844b720 83d7b97a 8fb1ebd3 f990f970 13302f6d
  e2b55a7b 70492037 56b1bae5 58eda63a 12d03fc5 3ffb342f c60a90d9 903f5ec3 9683e902 1821e36b
  5cb42e44 f16ef943 12533170 a3b82e71 54991618 fe18d07d 6712376b bdb27099 9f272907 590d6b85
  710b62c8 801ec66a e7b14958 a4957f6f 96c08010 15d95c7f f18d9e5d 17ebe21b 998b2843 24d6f405
  ef250100 be7be10d 7cc849d7 c1bc0dba
  ```

- **Limit:** only data loaded at scan time was seen (the area around the player). "No reference found" is not proof; playing with the station on is the final check.

### The name/logo array (owner+8)

- Entries are **0x18 bytes**:
  - u32 station id, then u32 station id again;
  - **u64 logo key** (two u32s that always appear together, for example `b2eff2d0 fd6bf09d` = `0xfd6bf09db2eff2d0`);
  - u32 0, u32 0.
- A locked station's second id word can differ (`914c61b6` has `6c6e7c4a`).
- In the game it is its **own heap block of exactly 0x240 bytes** (24 entries × 0x18). There is no spare capacity.
- Its order is the order in which the engine sorts stations into the menu. `914c61b6` sat between #7 and #8, and appeared there when unlocked.
- Native `0x677ff584ddfb6ef5` looks entries up **by id**, linearly: `title+0x4c07e20` → `title+0x2462970`.
- **The array's count is not what the menu uses** for its length. Lowering it to 23 changed nothing in the menu; only the lookup for the last entry fails.

### Logos: what the key resolves to

The logo key is a **64-bit texture name hash** for the title's streamed ("mip") textures. This was found by a subagent through static analysis plus live reads, and the final in-game test confirmed the drawing path.

Resolving a key to its texture:

1. `title+0x4f66960(key)` → `title+0x4f66ac0`. (An earlier note said VODKA patches it; no patch of it was found in VODKA's source or its cached copy, 2026-12-30. The mod detours it, see below.)
2. That checks optional alias tables, then binary-searches `g_tex_mip_files` (`title+0x929cf20`, count `title+0x929cf18`). Each file has sorted u64 keys at +0x10, a count at +0x20, and 8-byte texinfos at +0.
3. The texinfo `+6` is a **u16 slot**. `g_tex_mip_slots` is the pointer at `title+0x9c3e108`, with 16-byte slots: +0 texture, +12 levels requested, +14 levels resident.
4. The texture's description is at **`+0x38`**: u16 width, u16 height, … +7 format, +8 tiling, +0xA u16 levels. `+0x18` is VODKA's mip handle (bit 62).

All 24 logos are **256x256, 1 level, BC1 (format 71) or BC7 (format 98)**, in mip file 0, slots ≈1053–1083 (1418 for the donor in the final session).

**How the menu draws a logo:**

- `title+0x23110d0` calls **`image_from_key(creator, request, key, rect)` at `title+0x4037a10`**. Its first bytes are `41 56 56 57 53 48 83 EC 58`.
- That function finds the texture as above, checks it is resident, and calls **`image_make(*(creator+0x18), texture, 0, *(u32*)(request+0x10), 0x3fffff, key, &rect16)` at `title+0x4036f20`**, which wraps the texture as a Scaleform image.
- The menu calls `image_from_key` **once per logo per menu opening**: about 13 calls each over a session, so **there is no caching**.

**Why the logo is replaced the way it is:**

- VODKA never re-reads title memory for mip or loaded textures (headers of VODKA's `crates/larp-gpu/src/mips.rs` and `texevents.rs`), so overwriting a logo's pixels does nothing.
- VODKA **does upload textures that the title creates and fills through `tex_lock`/`tex_unlock`**.
- So the mod creates its own texture that way, and hands it to `image_make` in place of the donor's.

### Made-up logo keys need a texture index entry (run 20)

- With 5 packs on made-up keys (`0x52414449` + object), all 5 textures were made, but the menu showed **blank logos**. Reading the hook's own key counter from the running game: real keys reached `image_from_key`, **made-up keys never did**. Its callers (`title+0x23110d0`, `title+0xeb8760`, `title+0xebc1e0`) don't check the key, so the menu checks it earlier.
- `tex_find` (`title+0x4f66960` → `title+0x4f66ac0`) has a **hashed index**, used when the byte at `title+0x929df18` is 1:
  - 4096 buckets by `key & 0xfff`: u16 counts at `title+0x929df20`, entry-array pointers at `title+0x929ff30`;
  - entries are u64s sorted by their **low 41 bits = key >> 23**; bits 41..48 are the mip file, bits 49.. the texinfo index (`[[title+0x929cf20 + file*8]] + index*8`).
  - Live: the donor's entry → file 0, texinfo #2681 → slot 1179, matching the hook's log. Buckets hold 56–127 entries, 374535 in all.
- **Live test (passed):** a copy of one bucket with an extra entry (our key's bits, the donor's file/texinfo bits), then pointer and count swapped. **Test 1 Red's logo appeared**; restored afterwards.
- In the mod: the logo hook adds every made-up key this way (title's allocator, pointer first, then count), checks every 3 s, and adds them again after a rebuild (some title code clears the on byte, likely while rebuilding). The three globals are in modsig's `radio` group.

### Logos missing while the index is off (issue #15; 2026-12-30)

- Up to 1.5.2 the index entry was the only way in, and the mod did nothing, without a word in the log, while the index was off. In both full failing logs the textures are made but no key is ever added, for as long as the log goes on (42 minutes in one).
- **What turns the index off [code]:** the title clears `title+0x929df18` when it loads a texture pack (`.ttpf`, marked `ETPF`: `title+0x3bdd340`) or a list of duplicates (`EDUP`: `title+0x1acd830`). The rebuild (`title+0x5589860`) turns it on again, but only runs from one startup step (`title+0x1da5270`) and when packs are taken away (`title+0x3bdd9f0`). With it off, `tex_find` searches every pack in turn; the game's own logos are fine.
- **Who does it [seen live]:** a mod with texture packs of its own that load after that step. Leonida Outfitters 2.3.3 (formerly Wardrobe Studio), which both failing setups have, ships two. With it, the title has 57 packs and the index is on; 9 s later it has 59 and the index is off, and it stays off until the game closes. Nothing is wrong with that mod: any add-on pack with a `.ttpf` can do this.
- **The fix:** `tex_find` is detoured, and looks our made-up keys up as the template's, as the logo request already does. No index entry is needed or made. The entries stay as the fallback for when the lookup cannot be detoured. The log says whether the index is on.
- **To test it without such a mod:** `tools/radio/indexoff.py --set off` in the running game, then open the radio menu.

### The menu's text: station name, song title and artist (runs 21-24)

Under the logo the menu shows three lines: the station name, then the current song's title and artist. All three are **text labels** (32-bit hashes turned into text through the game's loaded text files). Full analysis in [RADIO-FEATURES.md](RADIO-FEATURES.md).

- **Name:** the label in the station's name/logo entry (word 1), which for base stations is the station id. Our entries carry our station's id, which has no text, so ours showed no name.
- **Song:** natives `0x2698153dbc2b0b9a` (title, `t+0x4bf3a10`) and `0x4561e0ba4d1ce9ca` (artist, `t+0x4bf39b0`) return `atStringHash("<text id>S")` / `"…A"` for the **car's current song** (the text id comes from a `{start_ms, text_id}` timeline on the playing track). Our stations showed the hidden object's own muted songs ("Kuku-Cha Ku-Cha").
- **Label to text:** label strings are read through `t+0x15047c0`; before showing a song label the menu checks it exists (native `0x8ba6c1b45c849525`) through **`t+0x375d280`** (`text(&hint, hash, flag)`, a direct lookup, no label string). Run 23: our song labels were handed out 216 times and never read, because that check failed.
- **The mod (radiotext.rs):** three detours, no game memory written:
  - A: `t+0x15047c0`, our labels → our text (the names go through it);
  - B: the two song natives, for the car our station plays on: our label for the track the live broadcast is on (`pm_radio_<object>_<i>S`/`A`, one pair per track);
  - C: `t+0x375d280`, our labels → our text (the songs go through it: 317 answers in run 24).
  - The text table is built once and only read on the hot path (many game threads, under the title's text lock). Markup characters are stripped.
- **Run 24: name, title and artist show under our stations like the base stations.**

### The crash of 2026-12-16 (probably not ours)

After about 9 minutes with 7 stations, the game hit its own `int3` at `t+0x43c5333`: a streaming memory total (`t+0x9c3e138`) went negative after one batch subtracted 344 MiB (all our logo textures together are about 1.75 MiB). Suspected first: the logo aliases (6 made-up keys sharing one texinfo). A 24-minute read-only watch (`tools/radio/streamwatch.py`) with heavy menu use: the total stayed between 39 and 82 MiB with no drift, and the shared texinfo's slot request counters stayed 0. So far there is no link to the mod; watch for it again. Details in RADIO-FEATURES.md.

### Making a texture with the title's functions (working)

All of this runs on a script thread (`dll_tick`):

1. Copy the **donor's description** (`texture+0x38`, 16 bytes). Set **+7 format = 28** (R8G8B8A8_UNORM), **+8 = 0**, and **+0xA levels = 1**.
2. `tex_create(0, &desc, 2, 2, 0, bind = 8, 1, &zero16, 0, 0)` at **`title+0x5204e60`** returns the texture. Its +0x18 was 0 for ours.
3. Make a lock block: 64 bytes, 16-aligned, zeroed. Set +0x30 = texture, +0x38 = 0 (level), +0x3C = 2 (write). Call **`tex_lock(&block)` at `title+0x5121690`** (VODKA's replacement). Afterwards +0 is the rows pointer and +8 the pitch, which was **1024**.
4. Write 256 rows of RGBA, then call **`tex_unlock(&block)` at `title+0x4e8abe0`**. VODKA uploads the texture at that point.
5. Keep the texture for the whole session. It is never freed.

### The title's allocator

- `alloc(alignment, bytes)` is at **`title+0x4d9c140`**. It is the *calling thread's* allocator, so call it only on a game thread. Its first bytes, `48 89 C8 48 89 D1 48 89 C2`, swap the arguments and jump to `title+0x3a10`.
- `free(memory)` is at **`title+0x4d9c130`**, which jumps to `title+0x3ab0`.
- Both are from VODKA's `crates/larp-game/src/mips.rs` (`alloc_aligned`, `free`).

**Why it matters (run 12):**

- A grown name/logo array allocated by the DLL landed at `0x238_xxxx_xxxx`, and the station **vanished from the menu**.
- The same array in a page inside the title's range showed the station with its logo.
- So the array must come from the title's allocator. Why is not proven: an earlier note here said title code keeps 32-bit offsets, but the by-id lookup (`title+0x2462970`) uses the whole pointer. What is known is that `0x238_xxxx_xxxx` is above 2^40, the highest address VODKA gives the title.

**Where the title's memory lies:** anywhere from 4 GiB to 2^40. VODKA's `XMemVirtualAlloc` (`crates/larp-hle/src/modules/xmem.rs`, `address_range`) leaves the place to Windows. It is usually `0x1_xxxx_xxxx`, but was `0x9_3xxx_xxxx` in report SC-X46N, the title's own textures included. 1.4.0 and earlier only took `0x1_0000_0000`..`0x3_0000_0000` and showed no stations there.

### Media volume (muting the game's station)

- The audio settings slider **"Media"** ("in-world media, such as the TV and radio") is a **global int 0..10 at `title+0x9f15e98`**.
- `title+0x759487c` is a **float 0..1** that the game moves toward the setting each frame. It is a smoothed volume, and writing it only causes a brief dip.
- Writing **0** to the int fades the game's radio and TV out in about 1.5 s. Dialogue, car sounds and effects keep playing.
- Writing the old value back fades them in again.
- These were found with a difference scan (`volscan`, below) using the slider values 10 → 3 → 10 → 7.

---

## The modules

All are in `apps/slopcast/src/` and declared in `lib.rs`. The station's parts start from `radio.rs` (started by `front.rs` when there is a station to play); the research modules start from `radioprobe.rs` `run()` (with `SLOPCAST_PROBE=1`). `radioslot` and `radiologohook` also run on `front.rs` `dll_tick`, once `radio.rs` has found every address.

**Addresses.** Every title address the station uses is a `crate::addr::Addr` key (its RVA in build `0x6af783d4`), resolved through the `radio` group of `crates/modsig/src/table.rs`: 11 signatures made with `examples/sigmake.rs` plus the current-station native by id. If any is missing, `radio.rs` logs `radio: off: not found in this build: …` and nothing runs. Struct offsets (owner `+0x40`, `+0x840`, record `+1`, texture `+0x38`, …) are still this build's; signatures move functions and globals, not layouts.

| Module | Role | Status |
|---|---|---|
| **`radio.rs`** | **The station's start.** Checks every radio address resolved, waits for the world, installs the logo hook and the player, and watches F11 (slot on/off, with a message for every switch, F11's or auto's: `notice.rs`). | **Working** (run 17) |
| `radioprobe.rs` | Detours the title's LOCK (`title+0x4b40`, taken by every native handler for COMMAND_LOCK `title+0xaad44e0`) to count native calls per handler. Names handlers by id via the modsig scan. F11 runs: automatic key-press runs (hold Left + Q/Tab/Shift), or toggles the slot. Writes `radio-probe.log` / `.counts`. Starts the research modules. | Research tool, optional. Heavy: it hooks every native call. |
| **`radiometa.rs`** | **Our stations' own slots** (CUSTOM-SLOTS.md). Detours the station build (`t+0x1dff060`). At its entry it loads the music chunk for our packs from memory through the title's own metadata loader, then logs the station count and which stations are the chunk's after the build. When it fails, there are no stations of ours, and `why_missing` gives the reason for the log and the message. See RADIO-FEATURES.md "The metadata loader". | **Working** (live tests A and B) |
| `radiochunk.rs` | Builds the music chunk for our stations (`build(objects)`), for `radiometa.rs` to load; no game access. Tested against `metawriter.py slots`. | **Working** (live tests A and B) |
| `radioargs.rs` | Detours chosen natives by id (`SLOPCAST_ARGS_IDS` or a built-in list). Logs args, results, pointed-at bytes and text to `radio-args.log`. Dedupes calls by fingerprint, including what the pointer arguments point to. Writes MARK lines. | Research tool |
| `radiotable.rs` | Memory search for the station ids. Finds the station list (count + sorted (id, ref) pairs) and the menu table, and follows refs and pointers. Writes `radio-table.log`. Also shares the memory helpers (`regions`, `read_into`, `read_u32`, `place`, `image_size`, `CHUNK`). | Research tool |
| `radiowatch.rs` | Hardware data watchpoints (debug registers on every thread, plus a vectored exception handler). Watches the station array (from the table search) or any owner offsets (`SLOPCAST_WATCH_AT`). Writes code addresses and stacks to `radio-watch.log`. | Research tool, worked well |
| `radiologo.rs` | First logo-texture search (sorted key runs). It found nothing; superseded by the subagent's findings. | Obsolete |
| **`radioslot.rs`** | **Our stations in the menu.** Shows the stations the game built for us (made hidden; clears 0x10) and grows the name/logo array by one entry each (the title's allocator, a pointer swap, then count\|capacity in one write) with our logo key. F11 toggles. `SLOT_AUTO` switches it on 15 s after the world loads and puts it back if a reload resets it. | **Working** |
| **`radioplay.rs`** | **Bookkeeping.** Playlists (WAV, any rate), the live broadcast position, and a hook on the current-station native (which station is current, which car is ours). The separate WASAPI player and the Media muting of runs 13-25 were removed (2026-12-17). | **Working** |
| **`radioengine.rs`** | **The audio, in the game's engine.** A hook on the Opus decoder's output step (`t+0x4e64b10`) writes our songs into our stations' decoders only (found each tick: station → track → sound → channel sounds → pcm source → decoder); a feeder thread keeps a two-second ring at 48 kHz, reading each song a quarter second at a time (`radiopack::wav::Reader`) at the level its pack's `lufs` asks for; the song being heard is tracked for the menu text. See [How the engine plays a station](#how-the-engine-plays-a-station). | **Working** (runs 26-33) |
| **`radiologohook.rs`** | **The logo.** Detours `image_from_key`, swaps keys (`LOGO_SWAP`), and with `LOGO_IMAGE` makes our texture once and draws it for the donor key. Counts calls per key into `radio-logo-calls.log` only with the probe on. | **Working** |

### How the engine plays a station

- **Which station is streamed:** the one in the player's car, as the game's current-station native names it (`radioplay::ours_on`). Our stations are menu stations, so traffic plays them too; streaming the first one found let a passing car's station win, and the player's went silent for about 10 s at a time (fixed 2026-12-18). With no recent answer from the native, the first station found is used.
- **One packet per mix pass:** when two of the station's decoders run in the same 20 ms step (a car nearby on the same station), both get the same packet. Each taking its own ran the song at twice its speed. Calls within 18 ms of the last read count as the same step.
- **Brief gaps:** while the game swaps a station's sounds, the walk can find no decoder for about 80 ms. The decoder fed before keeps getting our audio while it still runs the same stream and the game still names the station as on; after 1.5 s with no decoder the station is dropped and tuned in again.
- **The game's own track changes** (about every two hours: our stations play a 120-minute track of the game's underneath; up to 1.4.2 every 3-4 minutes, as the hidden station's songs ended): the game crossfades into its next track for about a second, and that track's decoders get silence, so our song dips briefly there and goes on, with nothing skipped. Feeding the incoming track as well was tried twice and dropped (see [Ruled out and dead ends](#ruled-out-and-dead-ends)).
- **Opening a song:** a header read and one quarter second, about 1-2 ms; the next song is opened on its own thread before the current one ends. (Reading and measuring a whole WAV took about 490 ms, which cut the audio for up to 4 s.)
- **Loudness:** Slopcast Studio measures each song (`radiopack::loudness`, ITU-R BS.1770) when a station is saved and writes `lufs`; for an older pack without it the mod measures the song itself, once, on a background thread.

### Beside other mods (ViceHook, VISE)

Other mods hook the same title functions, and either may get there first. `detour.rs` handles both orders:

- **We are first:** the other mod's hook goes over ours and calls it.
- **They are first:** the function starts with their jump (`E9 rel32`, or `FF 25 00000000` and an address; `jump_target`). We put our jump in its place and call theirs as the original. If the bytes change while we look, we look again (up to 5 times).

A check of a function's first bytes must use `detour::starts_as`, which takes such a jump as well. Comparing the bytes alone is what broke 1.2.0:

| Beside | They hook | What 1.2.0 did | In its log |
|---|---|---|---|
| ViceHook up to 0.30.0, when it is first | PLAYER_PED_ID `t+0x4504480`, first bytes | The whole mod stayed off: no stations | `slopcast: off: PLAYER_PED_ID … not detoured` |
| VISE 0.9.8, always first | `image_from_key` `t+0x4037a10` | Stations without pictures | `image_from_key … does not start as expected; off` |

ViceHook 0.31.0 takes its tick from a call inside PLAYER_PED_ID and leaves the first bytes alone.

Other mods can also change the station list: ViceHook's `radioStationAdd` gives the owner an array with spare capacity (64) and copies the entries it finds. So `radioslot.rs` takes a capacity above the count, and keeps a station whose entry is there already (`place`).

**To test the order:** on a fast PC we hook about 3 s before ViceHook, so its conflict does not show. Build a copy that sleeps 10 s before `hook::install` in `front.rs`. VISE needs no delay: it hooks `image_from_key` at start, and we do when the world begins.

The rest of the mod:

- `lib.rs` declares the modules and holds `DllMain`.
- `front.rs` makes the mod's folder (`mods\slopcast\` beside the DLL), reads `slopcast.ini` there (or beside the DLL), writes `slopcast.log`, waits for the title, resolves the addresses, starts `radio.rs` (and `radioprobe.rs` if asked for) and installs the hook. Its `dll_tick` calls `world::tick`, `radioslot::tick`, `radiologohook::tick` and `radioengine::tick`.
- `hook.rs` detours PLAYER_PED_ID: every call of it runs `perf::tick`, `addr::tick` and `dll_tick` on a script thread. It also has `call()`, which calls a native handler from there.
- `addr.rs` resolves every `Addr` key through `crates/modsig` at start. The `base` group (the hook and the world watch) and the `radio` group must be complete or the mod stays off; the `probe` group (LOCK, COMMAND_LOCK) serves only the research probe, and `perf` (GET_FRAME_COUNT) only the log.
- `perf.rs` writes one `perf:` line a minute, from the mod's own thread: the game's fps and slowest frame (from the title's GET_FRAME_COUNT; a "stop" is that count standing still for half a second or more: a menu, a loading screen or a freeze), the time spent in the script tick and in the decoder hook, how many texts were looked up, and which of our stations was on. It can't see work the mod makes the *game* do: for that, compare runs with and without the DLL at the same draws per frame (VODKA's `launcher.log` has both every 5 s).
- `about.rs` writes the `pc:` line (VODKA's version, build and edition, the processor, the graphics cards) and the `mods:` line (the other mods in the process) at start.
- The log goes through `NoAccount` (`front.rs`), which takes the Windows account's name out of every path with `radiopack::account`, as Studio's reports do. The `addr:` summary comes after the first minute, then only when an address failed.
- `world.rs` decides when the world began (the player is placed and the game clock runs).
- `notice.rs` draws the message for the player (On, Off, or why the stations can't be shown): the logo, whose waves light up or go out, in Studio's colours, scaled to the game's window. On and Off are one size. The logo without its waves is `assets/notice-mark.rgba`.
- `overlay.rs` puts it on screen, in a window of the mod's own at the game's top left. It is put back on top five times a second, because the game covers it when the player comes back from another window, and it waits while they are away. The probe's panel uses the same window.
- `title.rs` finds the title; `detour.rs` installs detours with the other threads suspended (see [Beside other mods](#beside-other-mods-vicehook-vise)); `xinput.rs` lets the DLL stand in for `xinput1_4.dll`.
- `crates/modsig/src/table.rs` holds the mod's 49 entries: `base`, `perf`, `probe`, `radio` and `wheel`.

---

## Station packs (format 1)

The goal is user-made stations, as many as the game allows. Slopcast Studio writes them; the mod reads them. Both use **`crates/radiopack`** (types, checks, loader), so they always agree.

A pack is one folder in the mod's folder, `mods\slopcast\radio\<station>\`:

```text
station.json     the description below
logo.png         8-bit PNG, any size (square is best); the mod scales it to 256x256
tracks\01.wav    the audio, as the json lists it (the app converts MP3/OGG/FLAC/M4A to WAV)
```

```json
{
  "format": 1,
  "name": "Slop FM",
  "logo": "logo.png",
  "volume": 0.8,
  "order": "in_order",
  "tracks": [
    { "file": "tracks/01.wav", "title": "Example Song", "artist": "Example Artist",
      "seconds": 213.5, "lufs": -14.2, "kind": "song" }
  ],
  "game": { "object": "5a9bf03c" }
}
```

- Required: `format`, `name` (max 40 characters), and `tracks` (at least 1, max 2000, each with a `file`).
- **What the game shows:** the logo in the station menu, and the name plus each track's `artist` and `title` on the mod's now-playing panel. Only fields with a use are in the format (description, genre, album and year were dropped, 2026-12-16). In the creator app the user edits only the name, the logo, shuffle, and each song's title and artist (prefilled from the file's tags); `volume`, `lufs` (each song's loudness, measured when the station is saved; the mod brings every song to the game's level with it), `seconds`, `kind` and `game.object` are filled in or left out automatically. (A per-track `gain_db` existed until 2026-12-18; it stacked on the mod's own loudness match and was dropped. Old packs that still have it load fine, and the value is ignored.)
- `order`: `in_order` or `shuffle`. A shuffle is fixed (seeded by the name), so the live broadcast stays where the clock says.
- `kind`: `song`, `ident`, `advert` or `dj`. Everything plays in list order for now; the kinds are for interleaving rules later.
- `game.object`: the number the station's id in the game is made from (8 hex digits). Saves name that id, so it must stay the same; Studio gives each pack its own. Leave it out and the mod picks a free one.
- Paths are relative to the pack and may not leave it. Unknown fields are ignored, so a newer app doesn't break an older mod. A newer `format` number is refused with a message saying so.
- Problems come back as sentences (the app shows them, the mod logs them). A pack with missing files is skipped as a whole.

**Slopcast Studio** (`slopcast-studio/`, Tauri 2 with plain HTML/JS) is the creator app. It finds the mods folder through the launcher's `%APPDATA%\app.skuza.vodka\launcher-config.json` (`mods` next to `larpExe`, or `modsDir` when set), or one the user chooses, and on save converts the songs to WAV, measures their loudness and writes the pack into `mods\slopcast\radio\` (the older `mods\radio\` while that still holds the stations). The user's originals are not moved. Its Game mod page installs the mod it carries (`crates/slopcast-install`): it finds the game exe as the largest `.exe` in the launcher's `gameDir`, checks it with `modsig`, and installs, updates or removes `slopcast.dll`.

---

## All slopcast.ini radio switches

| Switch | Values | Module | Effect |
|---|---|---|---|
| `SLOPCAST_PROBE` | `1` | radioprobe | Turns the radio research on (not needed for the station). |
| `SLOPCAST_META` | a chunk file (relative to `mods\slopcast\`) | radiometa | Research: loads that music chunk (`metawriter.py` output) in place of the one for our packs. |
| `SLOPCAST_CYCLE` | n | radioprobe | F11 run = n presses of hold Left + Q, 5 s apart (default: the 9-step run) |
| `SLOPCAST_ARGS` | `1` | radioargs | Log native args and results |
| `SLOPCAST_ARGS_IDS` | hex ids, comma-separated | radioargs | Which natives to log (max 24) |
| `SLOPCAST_TABLE` | `1` | radiotable | Memory search 30 s after load and after the F11 run |
| `SLOPCAST_WATCH` | `1` | radiowatch | Watchpoints armed by F11, for 45 s |
| `SLOPCAST_WATCH_AT` | `+0x840:4,+0x964:4,…` | radiowatch | Watch radio owner offsets (max 4) instead |
| `SLOPCAST_LOGO` | `1` | radiologo | Obsolete logo search |
| `SLOPCAST_SLOT` | `<number>,<logo donor station>` | radio, radioslot | Adds a station with the `.wav` files directly in the radio folder; its id is made from the number (8 hex digits). |
| `SLOPCAST_WHEEL` | `1`, `0` (default), `off` | radiowheel, radioview | `1`: the station menu is a wheel. Shift+F11 writes this line. `off`: the menu is not touched at all, so there is nothing to pick |
| `SLOPCAST_WHEEL_MOUSE` | pixels (`90`) | radiomouse | How far the mouse goes from the wheel's middle to its edge: less is quicker, more is finer |
| `SLOPCAST_SLOT_AUTO` | `1` (default), `0` | radioslot | Auto-on 15 s after load, kept on; `0`: only F11 |
| `SLOPCAST_ENGINE_TONE` | `1` | radioengine | Write a test tone into our stations instead of their songs (diagnostics) |
| `SLOPCAST_LEVEL` | `0` | radiolevel | Turns off the level stage (each song brought to about -12.5 LUFS, the game's stations' level, then a -1 dBFS lookahead limiter); on by default |
| `SLOPCAST_METER` | `1` | radiometer | Level meter: every 10 s, each station's loudness (LUFS) and peaks (dBFS) at the decoders, the game's and ours, in `slopcast.log` |
| `SLOPCAST_PLAY_DIR` | path | radioplay | Music folder (default `radio`, relative to the DLL) |
| `SLOPCAST_PLAY_VOLUME` | 0..2 | radio | The legacy ini station's volume (packs have their own) |
| `SLOPCAST_LOGO_HOOK` | `1` | radiologohook | Hook `image_from_key` and log calls |
| `SLOPCAST_LOGO_SWAP` | `<donor key>,<fallback key>` (hex u64); default `4565e7460cd71e92,718dc4e912037335`; `off` | radiologohook | The donor key to replace, and the fallback to draw instead |
| `SLOPCAST_LOGO_IMAGE` | — | — | No longer read: our textures are always made |
| `SLOPCAST_LOGO_BIND` | hex | radiologohook | Bind flags for `tex_create` (default 8, which works) |

**Logo keys seen**, as the u64 `(word3 << 32) | word2`:

| Station | Logo key |
|---|---|
| `bd4f1e73` (#1) | `0xfd6bf09db2eff2d0` |
| `914c61b6` (The Vault) | `0x718dc4e912037335` |
| `fd094486` (Thrillbilly Mud Club) | `0x4565e7460cd71e92` |

---

## Tools outside the DLL

The signature tests read the title's file. The original exe they name by default (`E:\crash\game\game_scarlett_master.exe`) is not on this PC, so point them at VODKA's cached image (below) or they silently skip:

```bash
MODSIG_EXE="$APPDATA/app.skuza.vodka/cache/images/larp-image-b99f876b74d4a77f.dll" cargo test -p modsig --release --test exe
```

New signatures: `cargo run -p modsig --features make --example sigmake --release -- <that file> NAME:0xRVA:f|g ...`.

The research scripts live in `apps/slopcast/tools/radio/`. All but `make_test_packs.py` only read the running game or the title's file.

| Tool | Use |
|---|---|
| `gamemem.py` | Read-only helpers for the running game: open the process, `rd`/`u32`/`u64`, region list, find values. The other scripts build on it. |
| `radiofeatures.py` | Everything the title keeps about each station, as a markdown report and JSON (see [RADIO-FEATURES.md](RADIO-FEATURES.md#the-tool-radiofeaturespy)) |
| `audiopath.py` | The radio audio path from a station's track to the Opus decoder, static or live |
| `stations.py` | Dumps the radio owner's 141 station objects (id, flags, record bytes) |
| `allrefs.py`, `classify.py`, `tables.py` | Every place a station id appears in the title's range, classified and tabled (how the safe hidden objects were found) |
| `names.py` | Hashes every string in the title's file and memory, and matches station ids |
| `streamwatch.py` | Watches the streaming memory totals over time (crash of 2026-12-16) |
| `make_test_packs.py` | Writes test station packs (numbered logos, tone tracks) into a radio folder |

Earlier tools (`logotex.py` and the other logo scans, the `dis/` disassembler, the `volscan/` difference scanner, `setint.py` / `setfloat.py`) lived in `target/radio-tools/`, which is git-ignored, and are gone. Their findings are recorded here and in [RADIO-FEATURES.md](RADIO-FEATURES.md).

The title's file used for static analysis is VODKA's cached copy, `%APPDATA%\app.skuza.vodka\cache\images\larp-image-b99f876b74d4a77f.dll`. VODKA patches this copy.

---

## Experiment log

| Run | What was tested | Result |
|---|---|---|
| 1 | Probe with manual F9 marks (F9 is VODKA's HUD key, so it was moved to F11 later) | Noisy. A group of 20 natives looked linked to the radio but was background noise. |
| 2 | Automatic run, 9 steps: menu ×3, next ×3, prev, off, on | 13 natives fire on every menu opening. `0x334fa1e9…` fires only on real changes. |
| 3 | Args logger on 21 candidates | **Station ids found** through the change event: bd4f→ef31→0d1d→1e46, prev returns to the right one, off = 0. `0x383462bd…` = current station. |
| 4–5 | Memory search for the ids | Slow at first (24 GB, GPU memory). Fixed: write-combined memory skipped, memmem used. False hits in the probe's own DLL were found and excluded. |
| 6 | 16-press cycle | Dedupe bug: the change event was missed (fixed later). The current-station native gave 13 ids. Station list found: count 22 + sorted pairs. |
| 7 | 25-press cycle | **All 22 playable ids in menu order**, wrapping at 22. 25 stations in total. |
| 8 | Menu table, owner, count lowered 24→23 live | 24-entry array with owner header (ptr, count, cap). **Count change had no effect on the menu.** |
| 9 | Hardware watchpoints on the array | Only menu use reads it. Found native `0x677ff584…` = info by id, and the owner global `title+0xab5cdf8`. |
| 10 | Args log of the menu natives | **`0xfb9357464d7135ea` = station at index.** Owner station list at +0x40, count +0x840, 141 objects. |
| 11 | Watch owner fields; live flag writes | `+0x964` = visible count. Visibility rule found. **Unlocking 914c and unhiding 5a9bf03c both gave 23 stations.** |
| 12 | Slot with a grown array | The DLL's own allocation hid the station; a page in the title's range showed it. An in-place entry rename also worked. |
| — | Unhide 4 more hidden stations | One plays a Flash FM track. Hidden objects reuse songs. |
| 13 | Audio player plus the Media scan | The user's WAV plays on the slot. Media found by volscan. Muting works. |
| 14 | Logo hook tests 1–2 | The menu calls `image_from_key` per logo per opening. **The key swap worked: the slot showed The Vault.** |
| 15 | Own texture (tests 3–4) | **Our own logo shows on the slot.** Created 256x256 RGBA8, pitch 1024, on the first try. |
| 16 | Auto-on (`SLOT_AUTO`) | **Confirmed: the slot switched itself on after load, with no F11.** |
| 17 | Stand-alone (`radio.rs`, no probe in the ini) | **Works.** Logo, player and auto-on all started without the probe; F11 off/on worked; after loading another save the station still played (the title had not reset its radio state, so auto had nothing to redo). Media back at 10 after the game closed. The game autosaved twice while ours played, without harm. |
| 18 | Addresses by signature (modsig `radio` group) | **Works.** `497 of 497 entries found`; every radio address from the resolver. |
| 19 | Safe-object scan (read-only, live) | No names found for the ids. 54 hidden objects with no specific references; `5a9bf03c` has 11. |
| 19b | Safe slot `29fa37df` | Works exactly like `5a9bf03c`. |
| 20 | 6 stations: legacy + 5 test packs on safe objects | **28 stations in the menu, menu normal; sound, switching and now-playing panel work.** Made-up logo keys blank: the menu never asked for them. A live texture-index entry made Test 1's logo appear. |
| 21 | Feature map (subagent, static) + live scan (`radiofeatures.py`) | All 141 stations read live; base names resolve; ours show no name and the hidden object's songs. |
| 22 | Text hooks A and B | **Our station names show.** Songs don't. A crash after 9 min (see above). |
| 23 | Counters | Song labels given 216 times, never read: the menu's exists check refuses them. Streaming watch: no drift. |
| 24 | Hook C on the exists check | **Name, title and artist show under our stations.** |
| 25 | Tab switch (Vehicle / On Demand) | Our logo vanished: the template texture was unloaded. Pointing the alias at a shown logo (AfroBank FM) made that one vanish too. |
| 26 | In-engine audio research + live codec check | Radio is Opus (decoders 30 → 45 → 86); one stereo decoder per station track; the chain to it found live. |
| 27 | Hook D with a test tone | **The game mixes our audio:** Media slider, muffling, ducking, pause, other cars all work. |
| 28 | Our songs through the engine; the logo request hook | Songs play like a base station; level settled at -1.9 dB (0.8); **logos stay after tab switches** (our keys requested as the template's). |
| 29 | Old player removed; text follows the heard song | Engine always on; the song text changes when the heard song changes and holds during a pause. |
| 30 | Songs read in pieces, loudness from the pack (2026-12-18) | Tune-in opens a song in 0-6 ms (was about 490 ms; the 4 s cuts are gone). `gain_db` dropped: it stacked on the loudness match. |
| 31 | The 10 s silences | Traffic on our stations: the first decoder found was a passing car's. Following the player's car station fixed it (18 min with no takeover). Swapping the hidden object (`6dea7657` for `1f512c01`) changed nothing, so the object was not the cause. |
| 32 | Feeding the incoming track in a game track change | Shared packets sped the song up (8 ms window) and then echoed. Packets lined up by each decoder's queue sounded in step (handover within 2-7 ms), but the volume went low, high, low through the crossfade. Reverted: the incoming track is muted again (a short dip). |
| 33 | Stopping the game's track changes | Not possible: our audio rides the hidden track's decoder, which stops when its file ends. `SKIP_RADIO_FORWARD` (`t+0x4bf9810`) only adds 300 s to every station's skip time (station `+0x3a8`, used by `t+0x2196e0`). |
| 34 | ViceHook 0.30.0 made to hook first (2026-12-23) | **1.2.0: no stations. With chaining: all work**, twice. |
| 35 | ViceHook 0.31.0 | All work, with F11 and two save reloads. Each reload rebuilt the texture index, and our logo keys went back in within 3 s; the station array stayed ours. |
| 36 | VISE 0.9.8 | **1.2.0: stations and sound, no pictures. With chaining: pictures too.** Song titles were fine in both. |
| 37 | The new message | On, Off and switching windows work. The failure message was only seen in a drawing. |
| 38 | The texture index switched off (`indexoff.py`), `tex_find` detoured (2026-12-30) | **All 3 of our pictures show**, also after switching tabs, in two runs; the base stations keep theirs. |
| 39 | Leonida Outfitters 2.3.3 with 1.5.2, then with `tex_find` detoured (2026-12-30) | The mod's two packs turn the index off. **1.5.2: our 3 pictures missing, as reported. With the detour: all 3 show.** |

---

## Ruled out and dead ends

- **GTA V radio native hashes**: the ids differ in this game.
- **Hijacking the audio with Spotify**: the Web API gives no audio, and capturing Spotify output breaks its developer terms. This was dropped before the station work began.
- **Lowering the name/logo array count** to remove a station: the menu's list doesn't use it.
- **Arrays allocated by the DLL outside the title's range**: the station silently disappears (see "The title's allocator").
- **Writing the Media volume float** (`title+0x759487c`): the game overwrites it every frame. Write the int setting instead.
- **Overwriting an existing logo's pixels**, or swapping `g_tex_mip_slots`: VODKA manages and uploads those itself.
- **Making up a new logo key** on its own: the menu never asks for it (run 20). It works once the key is in the texture lookup's index (see above).
- **img:// URLs and TxdStore**: logos don't use them.
- **Scaleform movies for logos**: logos are plain textures wrapped by `image_make`.
- **A faster cargo profile** (no LTO, incremental): proposed, and the user chose to keep fat-LTO release builds.
- **Ghidra**: the user skipped it. Targeted live disassembly (`dis`) was enough.
- **Feeding the incoming track of a game track change** (run 32):
  - the same packets to both decoders echoed, because the game reads each decoder ahead by its own queue: an int16 ring at decoder `+0x100` (size `+0x10c`, regions `+0x138`, a region's fill in bytes at `+8`), 120 ms when full and normally 90-108 ms full. The incoming one fills its queue in a burst seconds before the crossfade;
  - lining the packets up by that queue fixed the timing, but the game's fade curves do not add the same audio back to one level. The fade level was not in the track object, its sound or the sound's children.
- **Stopping the game's track changes** (run 33): with no track change the hidden song's file still ends, its decoder stops, and so does our audio.
- **A station object of our own** (a copy of a hidden one in the owner's list, which has room for 256): it would still play the donor's songs underneath, so it has the same track changes and dip. Not built.

---

## Risks and caveats

- **Title build**: every RVA here is for build stamp `0x6af783d4`. The station's addresses are resolved by signature (modsig `radio` group), so they follow a game update as long as the signatures still match; struct layouts are still this build's, guarded only by value checks (owner vtable in the image, donor 256x256, lock pitch, …).
- **Our stations need the game to build them** (CUSTOM-SLOTS.md). If an update breaks that, none is shown until the mod is updated; the message and the log say why.
- **Media volume**: if the game saves settings (or crashes) while our station plays, Media may stay at 0. It is restored on station change and on DLL detach.
- **Memory we allocate is never freed**: the grown array (a few hundred bytes per switch-on) and the texture (256 KB, once). The title might still read them, so freeing is unsafe.
- **The research probe hooks every native call** (the LOCK detour). The station no longer needs it; keep `SLOPCAST_PROBE` out of the ini for normal play.
- **Other mods that add stations**: ViceHook's `radioStationAdd` works beside ours (0.36.0, 2026-12-28). VISE's `station_add` (1.2.0) refuses while we have stations, since it wants exactly 141 in the owner's list (CUSTOM-SLOTS.md). ViceRadio: not tried.
- **Story unlocks**: if the game unlocks a station while our slot is on, it may rebuild the array itself. Auto mode detects a reset array and switches back on. Untested.
- **Experiments that write game memory**: don't save during them.

---

## What is left to do

Done since this list began: stand-alone start without the probe (run 17); addresses by signature (modsig `radio` group); safe hidden objects, given out to packs without `game.object` (`radiopack::free_object`); station packs in place of ini settings; several stations at once; each station's own name, song title and artist in the menu; audio through the game's engine, so muffling outside the car comes from the game (run 27); MP3, M4A, OGG and FLAC through Slopcast Studio, which converts to WAV; the research scripts copied to `apps/slopcast/tools/radio/`; faster tune-in, with songs read in pieces and loudness measured in Studio (run 30); the player's car station followed (run 31).

Still open, roughly in order:

1. **Auto-on after a save load that resets the radio**: every save loaded so far kept our state, so the code for a reset (`the title put its own radio state back`) is still untested. Also still to check: F11-off stays off across a load.
2. **DJ, ident and advert interleaving**: tracks already carry `kind`; the mod plays everything in list order. Needs rules (for example an ident every N songs) and a way to mark a file's kind in the app.
3. **One feeder per station**: the feeder streams one station at a time, so a second car on another of our stations hears silence.
4. **Clean-up**: decide whether to drop the legacy ini station (`SLOPCAST_SLOT` with WAVs directly in the radio folder) and the obsolete `radiologo.rs`; add tests for the engine's pure parts (the ring, the song-start marker).
5. **After a game update**: signatures follow functions and globals, but the struct offsets (see [The modules](#the-modules)) are this build's and need a re-check.

---

## Legal and content notes

- **Music:** the station must only play audio the player owns. For example, tracks exported from their own GTA V copy (Los Santos stations) or their own files. **Never ship extracted game audio** with the mod or in a release.
- **Logo:** the built-in logo is Slopcast's own drawing. A station pack's logo must be one its maker has the rights to.
- **This game's assets** (station names, logos, music) belong to their owners. The mod reads and reuses them in the running game only.
