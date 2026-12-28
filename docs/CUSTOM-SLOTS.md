# Plan: our own station slots instead of hidden stations

Status (2026-12-28): steps 1 to 4 are done. **The game takes our stations** (live test A). Live test B passed, also beside ViceHook 0.36.0 and VISE 1.2.0, with one side effect: VISE cannot add a radio station of its own (step 5, sessions 7 and 8). **The hidden stations are no longer used at all**: they were kept as a backup at first, and that was dropped on 2026-12-27. The code without the backup has run in the game too (session 6).

## Goal

Up to 1.4.2 each Slopcast station takes over one of the game's hidden stations (`radiopack::SAFE_OBJECTS`, 54 of them). After this change the game builds a station object for each of ours, from a small piece of audio metadata the mod hands it at start. No hidden station is touched.

What that gives:

- **No borrowed stations.** The hidden ones may be used by the game somewhere; "no use found" was never proof.
- **Far fewer dips.** Our audio replaces what the station's own track decodes, so when that track ends (every 3-4 minutes today) our song dips. Our own station can play the game's 120-minute track underneath, so that happens about every two hours.
- **Our own place in the menu.** The order is a number in the station's record.
- **More room.** The owner's list has 256 places and the base game uses 141, so 115 are free.

What stays as it is: the logo, text, engine and wheel code, F11, the pack format and Studio.

## How it works

1. At start, before the game builds its stations, the mod reads the packs and builds one metadata chunk in memory (about 900 bytes for three stations).
2. The mod detours the station build, `t+0x1dff060`. At its entry it loads the chunk with the game's own loader, through the game's `memory:` device. No file is added and no game file is changed.
3. The game's build finds our list, `RADIO_STATIONS_16`, and makes a real station object for each record.
4. The stations are made **hidden** (flag `0x10`). `radioslot.rs` then shows them as it does now: it adds the name/logo entry and clears the bit. So F11 and auto-on need no new code.

### The chunk

Type `0x56`, version word `0x045a88ea`, laid out as `metawriter.py` writes it. Per station:

| Object | Fields |
|---|---|
| Station record (class `0x10`, 100 bytes) | id; flags `0xaaaaa010`; `+0xc` menu order, from 24000 (the base menu ends at 23000); `+0x10` volume 0.0; the shared references of base station `acbc6409`; one track list |
| Track list (class `0x11`, 76 bytes) | category `2be42a81` (music); track array of `acbc6409`'s list `ec37e912`: one track, `248a04d7`, 120:31 |

And one station list (class `0x0e`) named `RADIO_STATIONS_16`. The last of the free lists (02-16) is the one a future content pack is least likely to use.

Everything shared is a reference by hash to what the game already has loaded. The mod ships no game data, and players do not need OpenRage.

### Station ids

`id = joaat("slopcast_station_<object>")`, where `<object>` is the 8 hex digits already in `station.json` (`game.object`).

- Existing packs work with no migration, and keep one id for good, also after a rename.
- The id must not be the hidden object's own: the game **merges** a record into a station whose id exists.
- Checked: the 54 derived ids are all different, and none is a station id or an object key in the game's chunk.

## What OpenRage is for

A development tool only, with read-only commands (`ls`, `extract`, `audio`), v0.9.0. Its GTA VI support is read-only, so it cannot write a pack for us; that is why the chunk is built in memory.

```
openrage --game <game> extract --expand-archives audio.rpf/entries/000014_224809cfb0444ed7.rpf -o <dir>
```

It provides the shipped metadata (2 s, 52 MB) that the chunk writer is tested against, and the names of the chunks. After a game update, run it again to check that every hash we refer to still exists.

## What was checked offline (2026-12-27, exe `e95020b2…a08993`)

| Question | Answer |
|---|---|
| Which manager holds the stations? | **2 (Music)**. OpenRage names the station chunk `config/music_common.dat86.rel`, and the build asks `t+0x4ddb100(2)`. The research of 2026-12-20 said 0 (GameObjects), so its load would have gone to the wrong place; corrected in step 1. |
| Does the memory device pass the loader's checks? | Yes, in the code. "Exists" (vtable `+0x168`) always answers `0x80`, never -1; "open" (`+0x20`) takes a read-only `memory:` path, and the loader opens read-only. |
| Is the writer right? | It writes all 7 standard-layout chunks of `core.metadata.rpf` back byte for byte. |
| Does a chunk for three stations resolve? | Yes: 900 bytes, 7 objects, no unresolved reference. |
| Does the menu order follow a field? | Yes. The sort (`t+0x10460c0`) uses record `+0xc`, plus 100,000 when locked and 2,000,000 when hidden. |
| Can the engine hook feed the long track? | It should: it plays through the same two channel sounds (`b301223e`, `20e07dff`) as ordinary songs, and its bank is there (7231.7 s). |
| Do more stations break the save? | The writer grows its list and skips hidden stations. The reader **skips ids it does not know** (`t+0x2462915`), so this block loads without the mod. |

## Steps

### 1. Bring the research onto a branch from main (done 2026-12-27)

The loader and the tools exist only as uncommitted files in the worktree of `docs/station-data`, which also holds the dropped Spotify work. Copy across, onto a new branch `feat/custom-slots`:

- `apps/slopcast/src/radiometa.rs`
- `apps/slopcast/tools/radio/audiometa.py`, `metawriter.py`, and the label changes in `radiofeatures.py`
- the `slots` group in `crates/modsig/src/table.rs`
- the additions to `docs/RADIO-FEATURES.md`

Correct while copying: manager 0 becomes 2 (in `META_MANAGER`'s and `CHUNK_NOTIFY`'s calls), "game-objects chunk" becomes "music chunk", and `testpack`'s default list `02` becomes `16`.

Result: it builds, and all seven `slots` addresses resolve in the exe, each signature matching once. `MODSIG_EXE` must name the exe: without it the tests look in `E:\crash\game`, and **pass without checking anything** when it is not there.

### 2. Live test A: does the game take our stations? (passed 2026-12-27)

`SLOPCAST_META` with a prepared chunk; the shipped path stays as it is.

Pass: the log says the chunk loaded, the station count is 141 + 3, and our ids are listed. The base stations still play.

**This is the go/no-go for the plan.** If it fails, nothing players use has changed.

Result, with the 900-byte chunk for three stations, up to the loaded world, then closed:

- The detour was in 0.7 s after the DLL loaded; the build ran 125 s after it, when the world began to load. No race.
- The loader took the chunk (music chunks 3 -> 4), and the build made **144 stations**: ours are `c499e8dc`, `095cd2e6` and `b5532d23`, hidden, at 140-142. The owner's list is sorted by record `+0xc`, so base station `48548c26` (99000) comes after them.
- Read from memory in the world: all 141 base stations there with their play state moving; each of ours has a current and a next track object. 25 stations visible (22 + 3), since today's three hidden-object stations worked beside them.
- No warning in the mod's log, no crash.
- **Not settled:** nobody listened, and it was not confirmed that our track object is the 120-minute one. Both belong to test B.

How it was run, with nothing installed: `LARP_MODS_DIR=<folder>` with `LARP_MODS_DIR_ONLY=1` loads only that folder's mods, `LARP_DATA_DIR` names a copy of the saves, and `SLOPCAST_PLAY_DIR` the installed packs; then `vodka.exe run <exe> --execute --console series-s`.

### 3. Build the chunk in Rust (done 2026-12-27)

New module `radiochunk.rs`: stations in, bytes out, no game access. Tests:

- its bytes equal `metawriter.py`'s for the same stations;
- one station, 54 stations, and none;
- ids are stable and distinct.

Result: `radiochunk::build(objects)`. Its bytes equal `metawriter.py slots`' for 1, 3 and all 54 objects (`apps/slopcast/src/testdata/slots-*.bin`); the file for three is the very chunk of live test A. No stations gives no chunk, an object given twice counts once, and at most 115 are taken. Nothing calls it yet: that is step 4.

To write the reference files again, after a game update for example:

```
python apps/slopcast/tools/radio/metawriter.py slots <core.metadata folder> <out.bin> <game.object> [...]
```

### 4. Switch over (done 2026-12-27)

- `front.rs`: start the slots first, before the wheel, since the station build runs once per game start.
- `radio.rs`: read the packs at that point, not after the world begins. A station's `object` becomes its new id.
- After the build, check that our ids are in the owner's list.
- `radioslot.rs`, `radiotext.rs`, `radioengine.rs`, `radiologohook.rs`: no change expected; they go by id.

If our stations are not there (the mod started late, a new game build), they are not shown, and the log and the message over the game say why.

How it was done:

- The packs are read before the title appears, and the chunk is made from them; the build cannot come first.
- When the world has begun, `radio.rs` `check` reads the ids in the owner's list. The log says `N station(s) in slots of their own`, and warns with the reason for those that are not in the game.
- When none is there, `radioslot.rs` switches nothing on, and the message reads "Can't show your stations", with the reason and where the log is.
- The legacy station (`SLOPCAST_SLOT`) has a slot too; the number in its setting is what its id is made from.
- For a short while during development a station without a slot went to a hidden object, and `SLOPCAST_OWN_SLOTS=0` forced that. Both are gone.
- Left out: looking for another mod's `RADIO_STATIONS_16`. If one is used in place of ours, our stations are not built and not shown; if ours wins, that mod's stations would be missing, and nothing says so. No mod is known to use it.

### 5. Live test B: everything players see

- [x] Three stations with logo, name, song and artist in the wheel
- [x] The same in the list (Shift+F11)
- [x] Menu place: after the base game's last station
- [x] Sound, tune-in, earphones on foot, an outdoor gym's radio
- [x] Pause and resume
- [x] Loudness next to a base station. Our record has `+0x10` 0.0, as 20 of the 23 shown base stations; all 54 hidden ones have -2.0. If that is a volume in dB (inferred), ours get 2 dB louder than in 1.4.2 and now truly match the base stations, since `radiolevel.rs` levels before the game's volume
- [x] 20 minutes on one station: no dip at 3-4 minutes
- [x] F11 off and on
- [x] Tab switch (On Demand) and back
- [x] Save on our station, load, play on
- [x] The same save **without the mod**: loads, and the car's radio is on something sane
- [x] A save made the old way on one of our stations: the car comes up on a base station, and the player picks theirs once
- [x] Restart: the station saved on comes back
- [x] A second save loaded in one session
- [x] Beside ViceHook 0.36.0, also with a station of its own (`radioStationAdd`)
- [x] Beside VISE 1.2.0
- [ ] A station of VISE's own (`vise.gameui.radio.station_add`): **refused** while Slopcast has stations; 1.4.2 allowed it
- [x] The build without the backup: the three stations as before

Session 1 (2026-12-27, 1.4.2 plus steps 1-4, copy of the saves), what the user heard and saw, beside the log:

- All three stations in slots of their own, none on a hidden one, no warning in the log. Logos, names and song titles right.
- 20 1/2 minutes on one station, through six songs: **no dips**, and the station never dropped out.
- The same loudness as the base stations.
- Earphones on foot (six minutes, then back in the car) and the radio of an outdoor gym: good.
- F11 off and on, also in quick succession: all three back and playing.
- Saved on our station and loaded: it came back by itself, on the same song. Still 144 stations, ours right after the 22 shown base ones.
- Two gaps in the feed (169 and 224 ms), each while flicking quickly through the stations, 0.2 s after landing on one; none while a station played. Whether 1.4.2 does it too is not known.

Session 2, the game started again: slots of their own again, and the station saved on came back by itself when the car was started. Pause, On Demand and back, switching list and wheel, and loading another save: all good, no warnings.

Session 3, no mods loaded (`LARP_NO_MODS=1`), the save made on our station: it loaded, nothing odd on the radio when the car was started, and the game's stations played normally. Our three stations were gone from the menu, with nothing left behind. About 11 minutes, no crash.

Session 4, the old way (`SLOPCAST_OWN_SLOTS=0`, since removed), only to make an old-style save on hidden "Xkalibvr". Session 5, the slots on, that save loaded: the car came up on **AfroBank FM**, a normal base station, not on the hidden station's own audio. "Xkalibvr" played on its slot once picked.

Session 6, the build without the backup: 144 stations, all three of ours in slots of their own and each played, F11 off and on, no warnings. Saved on "Xkalibvr" and loaded: it came back by itself. One gap in the feed (234 ms), again while flicking through the stations.

Sessions 7 and 8 (2026-12-28), driven by script: pictures of the wheel for logos, names and titles; the PC's sound output recorded and matched against the songs (0.67 to 0.94 for the right song at the right place, about 0.05 for any other). Beside each mod: all three stations played with the right logo, name, title and song, F11 off and on, saved on one of ours and loaded: it came back. No warning in our log.

- **ViceHook 0.36.0**, with a test plugin that adds a station. ViceHook puts its own array in place of ours (28 entries, ours copied); within a second `radioslot.rs` took it over and kept our entries. Its station and ours all played.
- **VISE 1.2.0**: `station_add` answers `not_supported`. Its `radio_publish_thunk` (`core/src/game_ui.cpp`) wants the owner's count to be exactly 141, and we make it 144. Control: the same VISE beside Slopcast 1.4.2 adds its station. It only touches VISE scripts that add a station. Nothing to do on our side, since the count is the title's real one; VISE could accept 141 or more.

### 6. Release

The release note must say:

- After updating, a car saved on one of your stations comes up on a game station. Pick yours once; from then on saves keep it.
- VISE scripts that add a radio station of their own do not work beside this version, until VISE changes its check. We saw no other conflict with VISE.

What dropping the backup means: if a game update moves one of the seven `slots` addresses or changes the metadata format, no station shows until the mod is updated. The message over the game and the log say why.

### 7. Later: more than 54 stations

Studio gives each pack a number from `SAFE_OBJECTS`. Any number would do now, so Studio could give out its own, up to the 115 the game has room for.

## Open risks

| Risk | How it is settled |
|---|---|
| The mod starts after the station build | Settled by test A: 124 s to spare. |
| The loader refuses the chunk for a reason not seen in the code | Settled by test A: it loads. |
| The player's vehicle or another save block keeps the station id separately | Settled by test B: the save loads without the mod, with nothing odd. |
| The random pick with a single long track | Settled by test B: 20 minutes, no dip. |
| A game update breaks the slots, and there is no backup | Accepted (2026-12-27). The player is told why; run the exe tests of `modsig` and the chunk's checks after each update. |
| Another mod uses `RADIO_STATIONS_16` | Log it when the list is there already, and use the next one down |
| More than 115 stations | Refuse the rest, with a log line: the game does not check the bound |

## Later, not part of this

DJ lines, idents and news on our stations, and songs in the game's own `.awc` files in place of the live feed. Both become possible once the stations are ours.
