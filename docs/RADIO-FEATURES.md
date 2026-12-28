# What a base radio station has, and how user-made stations can get it

Research notes for giving user-made stations every feature the game's own stations have. This builds on [RADIO.md](RADIO.md). All RVAs are `title+0x…` (written `t+0x…`) for title build stamp **`0x6af783d4`** (1794606036).

**How this was found (2026-12-16):** static analysis of VODKA's cached title image, plus the logs left by earlier live runs (`radio-args.log`, `radio-probe.counts`, `radio-logo-calls.log`). The first pass was static only. A later pass read the running game (read-only) and is in [Live results](#live-results-2026-12-16); it takes precedence where they differ.

Evidence labels:

- **[code]**: read from the disassembly.
- **[log]**: seen in an earlier live log.
- **[inferred]**: from shape and context only.
- **[live check]**: still to confirm in the running game; see [What still needs a live check](#what-still-needs-a-live-check).

---

## Contents

1. [Short answer: the text under the logo](#short-answer-the-text-under-the-logo)
2. [Live results (2026-12-16)](#live-results-2026-12-16)
3. [The station name](#the-station-name)
4. [The current song's title and artist](#the-current-songs-title-and-artist)
5. [From label hash to text](#from-label-hash-to-text)
6. [Proposal: our own name, title and artist](#proposal-our-own-name-title-and-artist)
7. [Inventory: everything else a base station has](#inventory-everything-else-a-base-station-has)
8. [The tool: radiofeatures.py](#the-tool-radiofeaturespy)
9. [Crash of 2026-12-16: streaming accounting and the logo alias](#crash-of-2026-12-16-streaming-accounting-and-the-logo-alias)
10. [In-engine audio path](#in-engine-audio-path)
11. [Logos that vanish after a tab switch (run 28)](#logos-that-vanish-after-a-tab-switch-run-28)
12. [Station data on disk (2026-12-19)](#station-data-on-disk-2026-12-19)
13. [New station slots: where things stand (2026-12-20)](#new-station-slots-where-things-stand-2026-12-20)
14. [What still needs a live check](#what-still-needs-a-live-check)
14. [Appendix: disassembly excerpts](#appendix-disassembly-excerpts)

---

## Short answer: the text under the logo

**Updated after the live run of 2026-12-16 (pid 15816):** see [Live results](#live-results-2026-12-16).

All three texts are **text labels**: 32-bit hashes the title looks up in its loaded text files. None of them is a literal string.

| Text | Where its label comes from | Evidence |
|---|---|---|
| Station name | The station's id or word 1 of its name/logo entry. Both are labels. For base stations they are equal. The Vault: id `914c61b6` = "The Vault Radio", word 1 `6c6e7c4a` = "The Vault". | [code] + live reads |
| Song title | Native `0x2698153dbc2b0b9a` returns `atStringHash("<text id>S")` for the **car's current track**. | [code] + live args log |
| Artist | Native `0x4561e0ba4d1ce9ca` returns `atStringHash("<text id>A")` the same way. | [code] + live args log |

- **Pressing Q/Tab in the menu tunes the car at once** (RADIO.md). So the song shown under the selected station is the car's current track, which these two natives give.
- Live: on the same car handle, they returned "Kuku-Cha Ku-Cha" / "HANSEL Y RAUL" while our legacy station `29fa37df` was on. That is text id 1225, a track of the hidden object's own (muted) audio. On Emotion 98.3 they returned "Dream Weaver" / "GARY WRIGHT" (text id 6042).
- These two natives are the only code in the image that builds `"%dS"`/`"%dA"` labels. Both format strings have exactly one reference.

**Proposal (two hooks, no game data written):**

1. Detour **`t+0x15047c0`** (label → text) to return our strings for our labels. Our **object ids** have no text in the game, so mapping each of our object ids to its station name fixes the name whichever of id or word 1 the menu uses. No change to radioslot is needed.
2. Detour the two track natives so that, while one of our stations is current, they return our own per-track labels.

The current track is the one `radioplay::live_position` gives from the wall clock. Details are in [Proposal](#proposal-our-own-name-title-and-artist).

## Live results (2026-12-16)

A read-only run of `radiofeatures.py` on the running game (pid 15816, title at `0x7ff9ed9d0000`), plus the coordinator's args log of that session. Output: scratchpad `rf2/radio-features.md`.

| What | Result |
|---|---|
| Text lookup | Works. 45 text files searched; 24 of 141 stations have name text. Each SwissTable value holds its **string pointer at `value+8`** (for every label checked). |
| Track labels | `f2de78e9`/`2c68ebfd` = "Kuku-Cha Ku-Cha"/"HANSEL Y RAUL" (text id 1225); `15390a96`/`0d04fa2a` = "Dream Weaver"/"GARY WRIGHT" (text id 6042). All returned by `0x2698…`/`0x4561…` on one car handle (`0xea5b2c51553b67b3, 0x2008e6b22f3f5`), alternating as the user switched stations. |
| Names | `914c61b6` (id) = "The Vault Radio"; `6c6e7c4a` (its word 1) = "The Vault"; `fd094486` = "Thrillbilly Mud Club Radio". `0xA4CB4487` (default) and `"OFF"` have **no text**. Our 7 objects (word 1 = id) have **no text**: that is why no name shows. |
| Station tracks | **Every station object, playing or not, keeps a current and a next track** at **`+0x20` / `+0x28`**, class `t+0x61da120`, each with its text-id timeline. Examples: AfroBank FM `+0x20` "Do I (Remix)"; Flash FM "Forever More", next "Turn Me On". Pointers at `+0x690`/`+0x698` are tracks too, but they belong to other stations (stale or shared, purpose unknown). The owner also points at 4 tracks (`owner+0xa28..+0xa58`). Our legacy `29fa37df` had no track at `+0x20` during the read (it was probably the one tuned in the car); the other hidden objects we use (`8d7f685c`, `1f512c01`, `ae41bfee`, …) had their own tracks. |
| Menu calls | `677ff584…` and `fb935746…` were called 377 times, 13 openings × 29 stations: per-station info and logo. The track natives were called 259 times, polled for the car. |

**Still open:** whether the menu draws the name from the id or from word 1. It only differs for The Vault, which is locked. The proposal does not depend on it.

## The station name

Native `0x677ff584ddfb6ef5` is handled at `t+0x4bf49f0`, then `t+0x4c07e20`, then `t+0x2462970` [code]:

```
t+2462975  movzx eax,dx            ; entry count (owner+0x10)
t+2462978  cmp [rcx],r8d           ; entry word 0 == station id?
t+246297d  add rcx,18h             ; next entry
t+2462986  mov dword ptr [r9+4],0A4CB4487h   ; not found: name label = 0xA4CB4487
t+246298f  mov [r9],r8d            ; out+0  = id
t+2462992  mov eax,[rcx+4]
t+2462995  mov [r9+4],eax          ; out+4  = word 1   <- name label
t+2462999  mov rax,[rcx+8]
t+246299d  mov [r9+8],rax          ; out+8  = logo key
t+24629a1  mov eax,[rcx+10h]
t+24629a4  mov [r9+10h],eax        ; out+16 = word 4
```

What this tells us about word 1:

- When the station has no entry, word 1 is replaced by a fixed hash (`0xA4CB4487`) instead of the id. So word 1 is a text label, not an id. A default name label fits.
- Base entries have word 1 = id [log, run 8]. The station-at-index native `0xfb9357464d7135ea` also falls back to a label: past the last station it returns `atStringHash("OFF")` = `0x077e9145` (`t+0x4c07dfa`) [code]. So **station ids are themselves text-label hashes of the stations' names.** Run 19 found no source string for them, which fits: label names do not ship in the game.
- The Vault (`914c61b6`) has word 1 = `6c6e7c4a`, not its id [log]. This is probably its own display label, for example a locked or teaser name [inferred].

**Which one does the menu draw?** It is either word 1 from `0x677ff584…`, or the id from `0xfb935746…`. For base stations they are equal, so this needs [live check] 1. The proposal covers both.

**What our stations show today [inferred]:** `radioslot` writes `(id, id, key, 0, 0)`, so the name label is the hidden object's id. If that hash has text, the menu shows the hidden station's own name; otherwise it shows nothing.

---

## The current song's title and artist

The two natives share one shape; only the format string differs [code]:

```
native 0x2698153dbc2b0b9a  t+0x4bf3a10 -> t+0x4c0bbd0 -> t+0x4c0bc70  "%dS"  (title)
native 0x4561e0ba4d1ce9ca  t+0x4bf39b0 -> t+0x4c0bd00 -> t+0x4c0bda0  "%dA"  (artist)
```

1. **Arguments.** The argument is a 16-byte script handle; the logs show the same one the current-station native gets [log]. `t+0x350170` turns it into an entity.
2. **The radio object.** `t+0x1977810` / `t+0x245d1b0` (vehicle) or `t+0x1be5130` (by entity type 2/3/4) find its radio object. The object used is the one at **`+0x1c0`** of that.
3. **The text id.** `t+0x2462c30(track)`:
   - reads the play position through vtable slot 0x88 (seconds × 1000 = ms);
   - calls `t+0xfbbea0(count = [track+0xbc], array = [track+0xc0], ms)`;
   - that returns the `text_id` of the last `{start_ms, text_id}` pair whose start is ≤ the position (1 if before the first).
4. **Formatting.** `t+0x4c0bc70` returns 0 when the text id is 0 or 1 (no text). Otherwise it formats `"%dS"` (or `"%dA"`) and hashes it with **`t+0x4fc2180(0, s)`**. That is RAGE `atStringHash`: joaat after folding through the table at `t+0x65b23b0` (A–Z → a–z, `\` → `/`).
5. **Result.** The result is the sign-extended i32 hash.

**Check against the logs [log]:** brute force gives exact matches for every logged pair:

| Text id | Title label | Artist label |
|---|---|---|
| 1124 | `0xe6c182d9` | `0xbd152f7d` |
| 2036 | `0x891b3bba` | `0x35b61529` |
| 8056 | `0x2c1761ca` | `0x772477df` |
| 9034 | `0x319df57b` | `0xff3610a8` |

`radiofeatures.py` includes this self-check.

**The track object [code + inferred]** is a separate class from the station object (vtable `t+0x61da120`; the owner's is `t+0x61da110`, one slot). It is like GTA V's radio track:

- slot 0x88 `t+0x51d3b90` gives the play position (a double at `+0x80`);
- slot 0x90 `t+0x4fc4550` gives a duration-like value (`+0x350`, `+0x328`);
- its reset `t+0x245afa0` clears a run of marker arrays `{u32 cap, u32 count, ptr}`:

| Array | Contents | Evidence |
|---|---|---|
| `+0xa8 / +0xac / +0xb0` | unknown | |
| `+0xb8 / +0xbc / +0xc0` | **text ids** (`{start_ms, text_id}`) | [code] |
| `+0xc8 / +0xcc / +0xd0` | another `{ms, value}` marker list. `t+0x245b240` picks the one at the play position; `t+0xfbbbbf` → `t+0xfbbe70` uses its count. | [inferred: DJ/beat markers] |
| `+0xd8 / +0xdc / +0xe0` | unknown | |
| `+0xf8 / +0x100` | unknown | |

How a station object reaches its track is not mapped yet. `radiofeatures.py` finds it live by scanning each station object's pointers for an object carrying a valid timeline ([live check] 3).

**What our stations show today [inferred]:** the hidden station's own audio keeps running (muted), so these natives return the labels of **its** tracks. For example, `5a9bf03c` would show its jazz tracks' names, or nothing if those text ids have no text.

**Note:** these natives take an entity, so a script can ask about any car's radio, not only the player's.

---

## From label hash to text

Most of this route was already known from earlier research on this same build; the radio menu is expected to use it too ([live check] 2).

**Making the label string.** Native **`0x2383ce86e9d52467`** (`t+0x37589b0`, args `(hint, label)`) makes a counted **label-string object** through `t+0x3758ae0` → `t+0x3758b00` / `t+0x3756d50`.

- Its vtable is `t+0x6501920`; slot 3 is `t+0x100b8d0`.
- In the 13-opening session it ran **722 times** (probe counts); `0x018eaffaa2c501e5` (690, a "label ready?" poll) ran about as often.

**The label-string object [code]:**

| Offset | Contents |
|---|---|
| `+0x10` | text pointer once resolved |
| `+0x20` | u32 block hint, u32 generation (checked by `t+0x53e9ea0`) |
| `+0x28` | **u32 label hash** |
| `+0x2d` | flags from the text entry |
| `+0x2f` | flags: bit0 = text copied to a pool, bit1 = missing, bit2 = text borrowed from a loaded file |

**Reading the text [code].** Slot 3 `t+0x100b8d0` takes lock `t+0x8fdca58` and calls **`t+0x15047c0(label, empty_if_missing)`**:

- That calls `t+0xc3f380`, which resolves lazily with `t+0xc3f3e0`.
- It then returns `+0x10`: null, or `""` when the flag is set, if the label is missing.
- **9 call sites** use `t+0x15047c0`, including slot 3 and slot 5 (`t+0x1504730`).

**Resolving the hash [code].** The route is `t+0xc3f3e0` → `t+0xc3f5d0` (lock `t+0xab444b8`) → `t+0x37580d0` → `t+0x3758400` → `t+0x4ffe10`:

1. **The blocks.** The loaded text blocks are an MRU list of u64 handles at `[t+0xab444a0]`, with count `[t+0xab4449c]`. Handle >> 32 indexes the block pointers at `[t+0xab44480]`. A block holds `+4` file count and `+8` → `{u32, u32 file id}` × count. Blocks and files are searched newest first.
2. **File id → handle.** `t+0x4da2470`: `((gen & 0x3f) << 22) | ((id − base) & 0x3fffff)`, with base and gen = `[t+0xab44388]` / `[t+0xab4438c]`.
3. **Handle → table.** `t+0x4ffef0`: the pool at `t+0xab44380` holds `+0x38` slots, `+0x40` stride, `+0x44` count and `+0x60` in-use bitmap. The table is `[[slots + idx × stride]]`.
4. **The table** is a SwissTable (`t+0x4ffe10`):
   - header: `+0` u32 group count (a power of 2), `+8` → groups;
   - a group is 0x110 bytes: 16 control bytes (`hash & 0x7f`; any byte with bit 7 set ends the search), then 16 slots `{u32 hash, u32 pad, u64 value}`;
   - probing starts at group `(hash >> 7) & mask`, then goes on to the next group.
5. **The value** is a text-entry object, asked through its vtable:
   - `+8` (out) fills the text pointer;
   - `+0x10` and `+0x18` give flags.

   Its layout is not decoded. `radiofeatures.py` looks for the string next to it, as a heuristic.

**The hash function.** `t+0x4fc2180(namespace, str)` dispatches through a per-namespace table at `[t+0x99fed18]` (0x58 bytes each, function at `+0x28`). Namespace 0 is `atStringHash`, confirmed by the brute force above.

---

## Proposal: our own name, title and artist

This is the minimal set: **hooks A, B and C, no game memory written**, and radioslot unchanged. Hook C was added after the live run of 15:13.

### Hook A: text for our labels, `t+0x15047c0`

Signature: `const char* label_text(LabelString* s, bool empty_if_missing)`.

- **Prologue:** `56 53 48 83 ec 28` (`push rsi; push rbx; sub rsp,28h`), 6 bytes with no branch. Nothing in the function branches back into them, so **`larp_loader::detour_found(t+0x15047c0, t+0x1504828, …)` can displace them.** It needs ≥ 5 whole instructions' bytes and no branches.
- **modsig signature** (unique in the image): `56 53 48 83 EC 28 89 D3 48 89 CE E8 ?? ?? ?? ?? F6 46 2F 04`.
- **The hook:**
  - `let h = *(s as *const u32).add(0x28 / 4)`;
  - if `h` is in our map, return our NUL-terminated UTF-8 pointer;
  - else call the original.
- **The map** (built when the packs load; strings never freed):
  - **each of our object ids** (for example `29fa37df`) → the pack's `name`. Ids we use have no text in the game (live), so there is no collision, and this covers both the id and word 1 (radioslot writes word 1 = id);
  - **each track's title label** → `title`, and **artist label** → `artist`. Labels are below.
- **Rules for the hook:**
  - It runs on many threads under the title's text lock, so no allocation, lock or logging on the hot path.
  - Use a sorted `Box<[(u32, *const u8)]>` published once, through an atomic pointer.
  - Clean the strings like `shopnames::plain`: the UI understands `~x~` and `<x>` markup.
  - Check the labels with `radiofeatures.py` (or `Text.lookup`) to be sure they have no game text.

### Hook B: the car's current song, natives `0x2698153dbc2b0b9a` and `0x4561e0ba4d1ce9ca`

| Native | Handler | First bytes | Gives |
|---|---|---|---|
| `0x2698153dbc2b0b9a` | `t+0x4bf3a10` | `56 57 48 83 ec 38 83 79 10 00` | title |
| `0x4561e0ba4d1ce9ca` | `t+0x4bf39b0` | `56 57 48 83 ec 38 83 79 10 00` | artist |

They have the same shape as `0x383462bd…`, which `radioplay.rs` already detours with `detour_found(at, at + 0x30, …)`, found by id through modsig.

- **The detour:** call the original, then, if radioplay's state says one of our stations is current, write `results[0] = label as i32 as i64`.
- **The labels:** `atStringHash(format!("pm_radio_{object:08x}_{index}S"))` for the title and `…A` for the artist, where `index` is the track that `live_position(lengths, clock_seconds())` gives now.
- **One label pair per track**, so the value changes when the song changes; the menu script polls about 20 times per second.
- **Which context:** the argument is the car's entity handle. The menu only asks for the player's car (live: one handle). To limit it, keep the handle `0x383462bd…` was last called with when it named our station, and compare.
- **No song:** return 0 when our station plays nothing. 0 is what the title returns for "no text".

### Hook C: text by hash, `t+0x375d280` (needed: live run of 2026-12-16, 15:13)

**What the live run showed.** With hooks A and B in:

- our name labels were read through `t+0x15047c0` 110 times, and the name showed;
- hook B handed our song labels to the script 216 times, but they were read through `t+0x15047c0` **0 times**, and no title or artist showed.

**Why [code + probe counts].** The menu script first asks native **`0x8ba6c1b45c849525`** whether the label exists. It ran 518 times in the 14:46 session and 1146 in an earlier one.

```
0x8ba6c1b45c849525  t+0x44bdc40 -> t+0x44f7020 (jmp) -> t+0x1cd5270
t+1cd5277  lea rdi,[t+0xab444b8] ; call LOCK          ; the text lock
t+1cd5288  hint = 0xffffffff00000000 (none)
t+1cd529f  call t+0x375d280(&hint, hash, 1)            ; text by hash -> const char*
t+1cd52aa  setne bl                                    ; result = text != null
```

Only a label that exists gets made into a label string (native `0x2383ce86…`) and read through hook A. Our song labels fail this check, so the script never asks for their text. Our name labels evidently are not checked this way.

**The text-by-hash function [code].** `t+0x375d280(u64* hint_inout, u32 hash, u8 flag) -> const char*`:

```
t+375d280  push rsi ; push rdi ; push rbx ; sub rsp,40h
t+375d28c  call t+0x37580d0          ; the text entry for the hash, or null
t+375d2a1  call t+0xc3f620           ; out = {}
t+375d2b3  call [entry vtable+8]     ; out+0x18 = text
t+375d2ba  mov rsi,[rsp+38h]         ; return out+0x18
```

It has 4 direct callers. `t+0x1cd5270` (the exists check) calls it, and that has about 17 callers of its own.

**The hook:**

| | |
|---|---|
| RVA | `t+0x375d280` |
| First bytes | `56 57 53 48 83 ec 40` (`push rsi; push rdi; push rbx; sub rsp,40h`): 7 bytes, no branch, nothing branches into them, so `detour_found` can take it |
| Signature | `56 57 53 48 83 EC 40 45 31 C9 31 F6 E8 ?? ?? ?? ?? 48 85 C0 74 29` (unique in the image) |
| Behaviour | if `hash` (edx) is one of our labels, return our NUL-terminated UTF-8 pointer and leave `*hint` alone; otherwise call the original |
| Map | the same one hook A uses |

- **Threads and locks:** callers hold the text lock `t+0xab444b8`, and some call it from any thread. As with hook A: no allocation, no locks, no logging; read only an immutable map published once.
- **Lifetime:** strings live for the session, because callers may keep the pointer.

**With A and C both in:** the exists check passes, the script makes label strings, and hook A gives their text. Names already work through A alone.

### Text entries (for reference; not needed by the hooks) [live]

A text file's SwissTable value is a 16-byte entry `{vtable t+0x6501a20, char* text}`, packed in arrays.

| Slot | Function | What it does |
|---|---|---|
| 0 | `t+0x3756740` | destructor: frees the text, then the entry |
| +8 | `t+0x3756770` | `out = {}`, `out+0x18 = text`, returns `text != null` |
| others | `t+0x4810` | `return 0` |

A single lower hook at `t+0x37580d0`, returning a fake entry built on that vtable, could serve both paths. **It is not recommended:** it would not fill the hint (`*rcx`, the block handle). Label strings keep that hint at `+0x20` and later check it (`t+0xc3f740` from `t+0x15047c0`), so their text would come back empty.

### What is not needed

- **No radioslot change.** Word 1 can stay the object id.
- **No text-table writes.**
- **Per-station song under stations that are not selected:** the menu only shows the song of the selected station, which is the car's current one.
  - If that turns out wrong, the base stations' songs come from their station objects' `+0x20` track. That would mean a third hook in whatever reads it. None was found statically: only the two natives build `%dS`/`%dA` labels.

### Risks

| Risk | Detail |
|---|---|
| Hook A misses some text | If some UI reads the label's `+0x10` without calling `t+0x15047c0`, it would miss our text. Fallback: also detour `t+0xc3f3e0` and fill `+0x10` (set bit 2 and clear bit 1 of `+0x2f`). |
| Other users of the object ids | Mapping an object id renames that hidden object wherever its id is shown. None of ours has text today, so nothing else shows it now. |
| Build | All RVAs are for build `0x6af783d4`. Add the modsig signatures. |

## Inventory: everything else a base station has

| Feature | Where it lives | How it is read | Can a user station get it? |
|---|---|---|---|
| **Menu slot** | Station object in owner `+0x40` list; record flag bits `0x04` (locked) and `0x10` (hidden); owner `+0x964` visible count (native `0xaf1fe2180e9df134` returns it [code]) | `t+0x245da9e` rebuilds the menu when the visible count changes (RADIO.md) | **Has it** (radioslot) |
| **Logo** | Entry `+8` u64 logo key → texture lookup | `image_from_key` `t+0x4037a10` | **Has it** (radiologohook) |
| **Name text** | Entry word 1 = name label; default `0xA4CB4487`; `"OFF"` label past the end | `0x677ff584…`, `0xfb935746…` → label string → `t+0x15047c0` | **Proposal parts 1 and 3** |
| **Song title / artist** | Track timeline `+0xbc/+0xc0` → `"%dS"`/`"%dA"` labels | `0x2698153d…`, `0x4561e0ba…` | **Proposal parts 2 and 3** |
| **Audio** | The record is an audio-metadata object (class byte **0x10**). Track lists are metadata objects of **class 0x11**, found by hash in metadata chunk 2 (`t+0x4ddb100(2)` → `t+0x5171e80`; class checked by `t+0x4dd33e0(obj, …, 0x11, 2)`) [code]. The record's `0x0020xxxx` words are probably offsets of its track lists in that chunk [inferred]. | The title's radio code (`t+0x244xxxx..0x246xxxx`) | **Has its own** (WASAPI player, game volume muted). The game's own track lists cannot carry our audio without real game audio assets, but the hidden station's decoded audio can be replaced: see [In-engine audio path](#in-engine-audio-path). |
| **Track-list hold-backs** (named "unlocks" before) | Per station: a hash map at **station object `+0x3b8` (buckets) / `+0x3c0` (count)**, nodes `{u32 list hash, u64 value, u64 next}`; the value holds `{+4 n, +8 entries (16 bytes, u64 key first), +0x10 bitset, +0x20 enabled}`. Also a global map at **owner `+0x860` / `+0x868`** checked first. A set bit means the list is **held back**: the station's track gatherer `t+0x245f090` skips it (see "List state `01` means held back"). Station **`0x48548c26`** is special (`t+0x51c3bb0`): its lists keep the state in bits 0–1 of the list's own flags. [code] | Native `0xf1fd815062f68265(station, list)` = is it held back (`t+0x4bf66f0` → `t+0x4c06480` → `t+0x2461d10`); `0x22d9b7eec3d13712(station, list)` = hold it back (sets bit 0, `t+0x24618b0`). `0x244be52884a66c63(station, list)` = release it (`t+0x4bfa7d0` → `t+0x4bfafe0` → `t+0x2461ab0`). The menu script asks this for `0x48548c26` with 11 list hashes on every menu step [log]. | Not needed: our playlist is ours. A pack could have "locked" tracks the mod controls itself. |
| **Random station** | Station id **`0xEBE23568`** picks a random visible one (`t+0x9c9040`) [code] | Station lookup by id | n/a |
| **Per-record values** | Record `+0x10` float, copied to the emitter (`[rdx+0x11c]`, `t+0x245e279`; owner `+0x979` and object `+0x655` switch it) [code], probably a volume like GTA V's AmbientRadioVol [inferred]. Record `+0x20` u32 is looked up as a metadata object of type `0x37` or `3` (`t+0x245dfbc`) [code]: a sound or DJ reference? [inferred]. Record `+0x38` is used when non-zero as a class `0x0c` lookup (`t+0x24616f6`) [code]. | Title radio code | Take them over as they are (we take over a hidden object's record). Our player ignores them. |
| **Flag bits `0x01` / `0x02`** | Record `+1`. For track lists, bits 0–1 = state, `01` = held back (above). For station records the meaning is unknown. The flag word looks like RAGE metadata tristates (`0xaaaa…` high pairs = "unset") [inferred]. | | Unknown, harmless so far |
| **DJ talk, idents, adverts, news** | Not located. In RAGE they are track lists of other categories under the same station [inferred]. The track's second marker list (`+0xc8..+0xd0`) is probably DJ/beat timing [inferred]. | | Our pack format has `kind` = `ident`/`advert`/`dj`; interleaving is the mod's own job. The game's DJ for the hidden object plays muted. |
| **Menu order** | The name/logo array order (RADIO.md) | | **Has it** (appended) |
| **Station changed event, current station** | Natives `0x334fa1e99a0a0520`, `0x383462bd52ad0e50` [log] | | Used by radioplay |
| **Per-vehicle or per-area preferred stations** | Not located. Candidates are the vehicle natives in `t+0x4a8xxxx` that take a vehicle handle (for example `0xf5794c05d9290abc` → `t+0x4aab310`), not mapped. | | Open |
| **Save/load of list releases** | Not saved: the radio save block (`t+0x2461f90` / `t+0x24626a0`) has no list state, and the session reset puts released lists back to held back (see "Releases are not saved"). | | A mod that releases a list must release it again after each load. |
| **383 natives** in the audio block `t+0x4bf0000..0x4bfb000` | Listed by `radiofeatures.py --static-only`; about a dozen are mapped | | |

---

## The tool: radiofeatures.py

Path: `apps/slopcast/tools/radio/radiofeatures.py` (uses `gamemem.py` beside it). It is read-only: it uses ReadProcessMemory only and never writes or injects.

```bash
cd apps/slopcast/tools/radio
python radiofeatures.py                 # live: finds vodka.exe and the title base from slopcast.log
python radiofeatures.py --pid 1234 --base 0x7ff9ef680000 --out some/dir
python radiofeatures.py --static-only   # no game: the radio natives in the cached image
```

It writes `out/radio-features.md` and `out/radio-features.json` (the folder is git-ignored). For every station object it gives:

- index, id, flag byte and bits, whether it is in the menu;
- its name/logo entry (name label, logo key, word 4);
- the **name text** (through a read-only copy of the title's label lookup);
- record fields: class, flags, `+0x10`, `+0x20`, `+0x38`, likely metadata refs, raw words;
- its track-list unlock map;
- any **text-id timeline** found on the object or on objects it points to (tagged when the vtable is the track class), with each entry's **title and artist** text;
- also the default and `"OFF"` label texts, the global unlock map, and track objects the owner points at.

**Tested:** static (6571 natives found), on a synthetic memory image, and **live on 2026-12-16** (141 stations, 24 names, 45 text files, track titles and artists resolved).

The `dis` tool (`target/radio-tools/dis`, git-ignored) gained two commands during this work:

- `sweep` disassembles across int3 padding;
- `calls <file>` lists each function's direct call/jump targets and rip-relative data, used for the call graph.

---

## Crash of 2026-12-16: streaming accounting and the logo alias

**What happened.** The game crashed after about 9 minutes with 7 user stations. VODKA's `crashes.log`: `int3` at **`t+0x43c5333`**, with `rax = 0xffffffffea800000`.

**Which counter.** `t+0x43c5333` is the assert after **`lock add [t+0x9c3e138], rax`**, not the one after `t+0x9c3e130` [code]:

```
t+43c52c3  mov rcx,[rsp+30h]            ; the streaming job
t+43c52c8  movsxd rax,[rcx+28h] ; shl rax,0Ch ; lock add [t+0x9c3e120],rax ; js -> int3
t+43c52e3  movsxd rax,[rcx+2Ch] ; ...           [t+0x9c3e128]
t+43c52fe  movsxd rax,[rcx+30h] ; ...           [t+0x9c3e130]
t+43c5319  movsxd rax,[rcx+34h] ; shl rax,0Ch ; lock add [t+0x9c3e138],rax
t+43c5329  cmp qword ptr [t+0x9c3e138],0 ; jns +1 ; int3   <- t+0x43c5333
```

So the job's `[+0x34]` was −0x15800 pages: **−344 MiB in one batch**. That is 1,376 times all 7 of our 256 KB logo textures together.

### What the totals are [code]

`t+0x43c50a0(job)` is called from `t+0x1b2bc0`. It runs once per streaming job (`t+0x20cf700` hands out jobs from a free list at `t+0x9c3e110`; the job's `+0x60` points at the mip-request ring `t+0x9c3e1a0`).

1. `t+0x1b2bc0` first measures four memory categories with `t+0x4f9a3d0(&out, job, category 3/2/0/1, …)`. That function walks the **general streaming scheduler's** lists (counts `t+0x98d26a8`, entries `t+0x98cc2d0`, module table `t+0x98d4b40`), so this covers all streamed asset types, not only textures.
2. `t+0x43c50a0` processes the job's ring of mip requests:
   - each entry is a texinfo pointer (`& 0x1ffffffffffffff8`) with requested levels in bits 61..63;
   - texinfo `+6` u16 is the slot; slot 0 gets one from `t+0x55cc180`, which counts slots in `t+0x9c3e118`, limit `t+0x9c3e11c`;
   - for each entry it updates the slot's level bytes (`+0xd`, `+0xe`), does `lock inc byte [slot+0xa or +0xb]`, and calls `t+0x4ecc4f0(slot, levels)`.
3. It then adds the job's five page deltas (`+0x28..+0x38`) to the totals at **`t+0x9c3e120..+0x140`**.

The ring part **never touches those totals**. The deltas are filled by the streaming loader/allocator; their writer is not located yet (the `add [reg+34h]` hits at `t+0x4f886dc` / `t+0x4f8de93` belong to a linear allocator).

### Can our logos cause it?

**Not on this evidence.**

- Our made-up keys share the donor's texinfo (#2681 → slot 1179). At most, they make the ring bump that slot's request **bytes** more often. Those bytes are byte-sized and only incremented here, so many requests could wrap them, which would change residency decisions. That does not move the page totals.
- `image_make` (called by our hook with our own texture) is not part of this path.
- A −344 MiB delta in a single job looks like a large eviction (an area or interior unloading) whose allocation was never added, or was added to another category.
- VODKA replaces the title's mip handling (`crates/larp-gpu/src/mips.rs`), so a VODKA-side cause or a budget override cannot be ruled out. The launcher has `streamBudget`, `cardBudget` and `keptMipsMb` options, all null here.

**[inferred]** The alias is not proven innocent. But nothing found statically links it to this counter, and the size of the delta argues against it.

### The gate that refused made-up keys

**Not found statically.**

- `image_from_key`'s callers `t+0xeb8760` / `t+0xebc1e0` come from the UI command dispatcher `t+0xea9fa0` / `t+0xea7550` (a switch on command hashes). They pass the key on unchecked.
- `tex_find` (`t+0x4f66960`) has 46 call sites in 25 functions, including texture-exists natives `0xd1acb47f05307118` (`t+0x44bdca0` → `t+0x44f7000`) and `0xbd5ab7ae2f0dabe6` (`t+0x44c24e0` → `t+0x44f14c0`). Neither ran in the logged session.
- The gate is most likely where the menu's image command is posted, which is not mapped.
- **To find it live:** with the index entries switched off, log the return addresses of `tex_find` calls whose key is one of ours. radiologohook could do this with a counting detour on `t+0x4f66960`; note RADIO.md says VODKA patches it, so check that it can be detoured first.

### Options for drawing our own textures, ranked by risk

| # | Option | Risk | Notes |
|---|---|---|---|
| 1 | **Measure first.** Run `tools/radio/streamwatch.py` (read-only) in three sessions: no stations, legacy only, 7 stations. Watch `t+0x9c3e120..140`, slots used, and slot 1179's bytes. | none | If category `0x138` drifts down without our stations too, the crash is not ours. If slot 1179's `+0xa`/`+0xb` bytes climb steadily with the menu open, the alias is in play. |
| 2 | **Hook the gate** for our keys only (once found, see above), and remove the index entries. | low (no shared texinfo, no index writes) | Needs the live search above. |
| 3 | **Keep the alias, but no streaming for it.** In `image_from_key` our keys already never reach the original. If (1) shows slot 1179's request bytes climbing, give each made-up key a different **real** texinfo that is always resident and unused by the menu. | medium | That needs a texinfo with a slot the title never evicts; not found. |
| 4 | **A private texinfo or slot** added to a mip file | high | Mip files are sorted arrays VODKA streams. Do not do this. |
| 5 | **One real donor key for every station**, choosing the texture by call order in `image_from_key` | medium | No index writes at all, but it depends on menu call order, which is fragile. |

**Live, 15:13–15:17 (3 minutes of heavy menu use with 7 stations):** totals stable; `t+0x9c3e138` between 45 and 54 MiB with no drift; slot 1179's request bytes stayed `00 00`. **The alias showed no effect on streaming in this run.**

### What to verify live

1. Run `streamwatch.py --slot 1179` across a 10-minute session with 7 stations and the menu used often, and once without our stations. Watch whether `t+0x9c3e138` falls toward 0, and whether slot 1179's `+0xa`/`+0xb` grow.
2. Look for the same crash (`t+0x43c5333`) in sessions without user stations, in VODKA's `crashes.log` history.
3. If (1) implicates the alias, find the gate (`tex_find` callers for our keys, above) and move to option 2.

## In-engine audio path

**Goal:** user stations heard through the game's own audio engine, like the base stations: game volume sliders, ducking under dialogue and phone, muffled outside the car, positional radios. Today `radioplay.rs` plays our songs through its own WASAPI stream and mutes the Media slider.

**How this was found (2026-12-16):** static only, from the cached title image (build `0x6af783d4`), VODKA's larp-hle source, and `launcher.log`. The game was not running, so nothing here has been read live yet. Labels as above: **[code]**, **[src]** (VODKA source), **[log]**, **[inferred]**.

### Short answer

1. The title has a **decoder factory** at `t+0x4ee95f0`, keyed on a wave format byte [code]:

   | Format | Decoder class (vtable) | Size | Backend |
   |---|---|---|---|
   | `0x0b` | Opus, `t+0x65f4730` | 0x5b60 | `xapu.dll`. VODKA's `larp-hle/src/modules/apu.rs` decodes it with libopus 1.5.2. |
   | `5` | XMA, `t+0x65f4fc0` | 0x2028 | `AcpHal.dll` XMA contexts. VODKA's `audio.rs` decodes them on its "XMA decoder" threads. |
   | `0..3` | PCM, `t+0x65f4f30` | 0x570 | none |

2. **Both Opus and XMA are in use** in this game [log]. `launcher.log` shows the apu workers (Opus) and the XMA decoder threads starting in the same session. **Radio music is Opus** [live, 2026-12-16]: Opus decoders went from 30 with the radio off to 45 on a base station, while XMA did not rise.
3. **The decoded PCM goes to the game's own mixer** [code + src]:
   - VODKA only decodes. Its `audio.rs` says "SHAPE's other units (rate conversion, EQ, filters, mixing through flowgraphs) are not emulated".
   - The title mixes in software and sends the result to WASAPI.
   - So whatever PCM a decoder hands back is volume-scaled, filtered, ducked and panned by the title like any other sound [inferred, from RAGE's design: voices → submixes → categories].
4. **Recommended:** replace the PCM of **our hidden station's Opus decoders** right after decode. The hook goes in the Opus decoder's "take the decoded output" function, **`t+0x4e64b10`**, which runs once per 20 ms packet on the mixer thread. Our samples are written into the decoder's float output buffer just before the title converts them to int16 for its ring buffer.
   - Everything after that point is the game's: the volume sliders, ducking, occlusion, emitters, pause.
   - **Which decoders are ours is now confirmed live:** track sound → child sounds → pcm source id → pool → decoder. See [Which decoder is ours](#which-decoder-is-ours-confirmed-live-2026-12-16).

### The path, end to end

```
station object (owner+0x40[i])
  +0x20 current track / +0x28 next track         (class t+0x61da120)                      [code, live]
     +0x78 -> metadata, word +8 = audio timer id
     +0x80 start (double), +0x88 offset          position = timer - start + offset, while the track is "virtual"
     +0x340, +0x348 sound handles                (both stopped by t+0x245ae70)            [code]
        -> sound object (pool [t+0xab73aa0]); +0xfe &3 == 2 = playing, +0x170 play time (s)  [code]
           -> ... streaming sound -> stream player (+0xc8 channel players, count +0xc4)       [code, chain not mapped]
                 channel player [+0] = decoder made by t+0x78560 -> factory t+0x4ee95f0       [code]
                    Opus decoder (vtable t+0x65f4730), stream id at +0x5b58
                      update (vtable slot 5)  t+0x4e641f0 on the mixer thread:
                        reads [i16 length][Opus packet] pairs from its input block (+0x10 + i*0x60, read ptr +0x10)
                        submit  t+0x4e64710 -> queue t+0x9ae8c70/80 -> t+0x4f20ad0 -> XApuEnqueueCommand (PROCESS)
                        mixer frame t+0x6d8da0 -> t+0x4eaa840: XApuDequeueResult, state 4 -> 5, keeps output bytes
                        take output t+0x4e64b10: float -> int16, write ring (decoder+0x100) via t+0x4e64f00
                    the stream player reads that ring -> voice -> submixes -> categories (Media) -> WASAPI   [inferred]
```

#### The track's clock [code]

`t+0x51d3b90`, track vtable slot 0x88, gives the play position:

- **While the track is virtual** (`start >= 0`): `timer[ [track+0x78]+8 ] − [track+0x80] + [track+0x88]`. The timers are `t+0x51d3c40(id)` → `[t+0xa924088] + 0x1660 + 0x3030 + id*0x468`, a double that is valid when the byte at `+0x460` in the entry is set, for ids up to 0xcc.
- **Otherwise** it uses the sound at `+0x340`: `[sound+0x170]` rounded to ms, if the sound's state is 2.

So base stations already run as a live broadcast on an audio timer. Our station should use the **same timer** as its clock, so it pauses when the game's radio pauses (live check 5).

#### The Opus decoder [code]

Made by the factory for format `0x0b`:

| Offset | Contents |
|---|---|
| `+0x08` | format, `0x0b` |
| `+0xdc` | sample rate, 48000 |
| `+0xe0` | channels (byte) |
| `+0xd4` | 960 × channels, from `imul eax,r8d,3C0h` |
| `+0xf4` | current input block (0/1); each block is 0x60 bytes at `+0x10` |
| `+0x100` | the int16 ring buffer |
| `+0x5b58` | xapu stream id |

- **Packets are 960 frames (20 ms) at 48 kHz.** `t+0x4f20ad0` sends `frame_count = 0x3c0`, `output_length = channels * 0xf00`, `input = packet + 2`, `input_length = len − 2`.

The PROCESS command `t+0x4f20ad0` builds [code], matching the `Process` struct in `apu.rs` [src]:

```
t+4f20b25  mov dword ptr [rsp+20h],3            ; kind = PROCESS
t+4f20b31  mov [rsp+24h],eax                    ; stream = job+0x14
t+4f20b3e  mov dword ptr [rsp+44h],3C0h         ; frame_count = 960
t+4f20b5c  mov [rsp+48h],ecx                    ; input_length = job+8 - 2
t+4f20b6b  imul eax,1E00h ; lea rax,[rcx+rax+14000h]   ; output = memory + 0x14000 + slot*0x1e00
t+4f20b91  imul eax,0F00h                       ; output_length = channels * 0xf00
t+4f20bb8  call t+0x5f40140                     ; -> [t+0x6794158] XApuEnqueueCommand
```

#### Globals [code]

| Address | What |
|---|---|
| `t+0x9ae8960` | XApuConnect handle |
| `t+0x9ae8960 + 0x330 + stream*12` | `{u32 state, u32 output bytes, i32 buffer slot}` for 256 streams |
| `t+0x9ae8968` | free stream id head (0x100 = none) |
| `t+0x9ae8b6a` | free buffer-slot head |
| `t+0x9ae9890` | ConnectInput: process 1, 256 streams |
| `t+0x9ae98a8` | connection memory: inputs at `slot*0x280`, float outputs at `0x14000 + slot*0x1e00`, interleaved (the title converts them in order) |
| `t+0x9ae8930` | live decoder count |

**Stream states** (`t+0x4eaa940` sets them; the dequeue loop `t+0x4eaa840` reads them):

| State | Meaning |
|---|---|
| 1 | activating |
| 4 | ready, or a packet is in flight |
| 5 | result ready |

On a PROCESS result in state 4, the loop stores `result.output_length` at `+0x334` and sets state 5.

#### Who calls what [code]

- **The xapu calls are made only from the title's own wrappers**, through thunks `t+0x5f40110..0x5f40150` → IAT `t+0x6794140..0x6794160`:
  - Connect: `t+0x43aee50`
  - Activate: `t+0x4ee9920`, vtable slot 1
  - Deactivate: `t+0x4f20900`, slot 2
  - Reset: `t+0x48390`, slot 17
  - Process: `t+0x4f20ad0`
  - Dequeue: `t+0x4eaa840`, called from the mixer frame `t+0x6d8da0`
- **There is exactly one call site per xapu function** (several for Enqueue).

#### VODKA's side [src]

- `apu.rs` decodes each PROCESS when it is queued, on `larp-apu-N` threads (`LARP_AUDIO_ASYNC`). It writes float PCM into the title's buffer and posts the result.
- **All of this is in `vodka.exe`.** The mods-folder DLL is built with `crates/slopcast-hle`, which contains only the shop, overlay, input and save parts. It has no `apu`/`audio` code and no handle on VODKA's internals.
- The title's imports are bound by VODKA to its HLE exports: `larp-loader/src/prepare.rs` empties the import directory and binds the IAT from `info.imports`. So the DLL can reach the decode path only through **title code** (detours) or the **title's IAT slots** (`t+0x6794140..`, pointer swaps). Both are in-process and leave `vodka.exe` unchanged on disk.

### Interception options

| | (a) Replace PCM after decode | (b) Replace Opus packets before decode | (c) Replace the asset |
|---|---|---|---|
| **Where** | Detour `t+0x4e64b10(decoder)`: before calling the original, overwrite `[[t+0x9ae98a8] + 0x14000 + slot*0x1e00]`, `bytes = [t+0x9ae8960+0x334+stream*12]`. Alternative: IAT-swap `XApuDequeueResult` (`t+0x6794148`) and overwrite `out->output` after it returns. | Detour `t+0x4e64710(decoder, len, 1)` or the PROCESS builder `t+0x4f20ad0(job)`; point the input at our packet | The AWC/stream data in `audio.rpf` (RPF9 archive) as the title streams it (`files`/`dstorage` modules) |
| **Our data** | float PCM, 48 kHz, the decoder's channel count, 960 frames per call. Decode our files on our own thread ahead of time | Opus packets with the stream's parameters (48 kHz, the channel count, 20 ms), from an encoder (`crates/larp-opus` has libopus' source, encoder included) | A whole replacement track in the game's container, with its metadata |
| **Which stream is ours** | the decoder pointer (rcx) is in hand; needs decoder → track (below) | same | Not needed for streaming, but our tracks would have to exist in the metadata |
| **Length, track changes** | We ignore the game's track lengths and feed our own broadcast (below). The game's track keeps its schedule; only its sound is replaced | Same, but the decoder state carries over between packets, so a switch clicks unless we reset the stream | Fixed by the asset. Arbitrary lengths would need new metadata |
| **Threads** | mixer thread, every 20 ms per decoder: a memcpy from a ready buffer, no locks, no allocation | the same thread, plus packet framing | n/a |
| **Risks** | the decoder ↔ station mapping; stereo split into 2 mono streams; the first and last packets of a track are shorter (`first_frame` skip) | encoder cost; Opus state across the switch; the `[i16 len]` framing and the 0x282 size cap (`t+0x4e6472e`) | RPF9 format and encryption, 28 GB archive, metadata; by far the largest |

**Recommendation: (a), detour `t+0x4e64b10`.**

- It is the smallest change that keeps every later stage the game's.
- It needs no encoder.
- The function is entered once per finished packet, with the decoder in `rcx`, on the mixer thread.

### Hook D: Opus decoded output, `t+0x4e64b10`

| | |
|---|---|
| RVA | `t+0x4e64b10`; function end `t+0x4e64eae` (.pdata) |
| First bytes | `55 56 57 48 89 e5` (`push rbp; push rsi; push rdi; mov rbp,rsp`): 6 bytes, no branch, and nothing in the function branches into them, so `larp_loader::detour_found(t+0x4e64b10, t+0x4e64eae, …)` can take it |
| Signature (unique in the image) | `55 56 57 48 89 E5 48 89 CE 8B 89 58 5B 00 00 48 8D 15 ?? ?? ?? ?? 48 63 C1 48 8D 04 40 44 8B 8C 82 38 03 00 00` |
| Callers | vtable slot `0xa0` of `t+0x65f4730`, and directly from `t+0x4e6434b` inside the update `t+0x4e641f0` once state 5 is seen (`t+0x4e644c0`) |
| What the original does | `n = [tbl+0x334+s*12] >> 2` floats at `mem+0x14010+slot*0x1e00−0x10`, scaled by 32767 (`t+0x615b954`) to int16; `t+0x4e64f00(decoder+0x100, pcm, n*2)`; state → 4; frees the buffer slot (`t+0x4e64eb0`); returns `n*2` |

**The global's address from the match.** `tbl = t+0x9ae8960` is the `lea rdx,[rip+X]` at match `+0xf` (disp32 at `+0x12`, next instruction at `+0x16`). The memory pointer `t+0x9ae98a8` is the `add rdi,[rip+X]` in `t+0x4f20afe`; or use `tbl + 0xf48`, which is the same build's layout.

**The hook:**

```
hook(decoder):
  if is_ours(decoder):                                  // a set of decoder pointers, see "Which decoder is ours"
     s     = *(i32*)(decoder+0x5b58)
     e     = tbl + 0x330 + s*12
     bytes = *(u32*)(e+4); slot = *(i32*)(e+8)
     if slot >= 0 and bytes > 0:
        ch  = *(u8*)(decoder+0xe0); frames = bytes / (4*ch)
        dst = *(u64*)(t+0x9ae98a8) + 0x14000 + slot*0x1e00
        copy `frames` frames of our PCM (interleaved; channel = this decoder's channel if the stream is split) to dst
        advance this decoder's cursor by `frames`
  return original(decoder)
```

**Rules:**

- **No locks, allocation or logging on the hot path.** The PCM comes from a lock-free ring that our own decode thread fills ahead of time (WAV/MP3 → 48 kHz float). The current `radioplay.rs` decoder can feed it instead of WASAPI.
- **Silence when we fall behind:** if the ring is empty, write zeros, so the game's own song never leaks through.
- **No game memory outside the decoder's own output buffer** is written, and that buffer is freed right after the original runs.

### Which decoder is ours (confirmed live, 2026-12-16)

**Read live, read-only:** pid 11448, title at `0x7ff9f6820000`. The user sat in a car tuned to our station `1f512c01`, with radioplay's WASAPI player off and the Media slider at 10. `audiopath.py --chain` and the scratch scripts behind it produced these results.

**The chain [live + code]:**

```
station object +0x20 track
  +0x340 sound handle -> sound (vtable t+0x65f9580), resolved by t+0x4da31b0 (below)
     u16 child indices at +0xb4, +0xb6, ... (0xffff ends), in the SAME pool bucket
     -> sound (vtable t+0x65f9010)
           u16 children at +0xb4.. -> 2 channel sounds (vtable t+0x65f7e20)
                 u16 +0x21c = pcm source id   (both channels: the same id)
                 u16 +0x21e = channel 0 / 1
pcm source = [t+0x9af29f8] + id * u32[t+0x9af2a04]     (count u32[t+0x9af2a00] = 0x500, stride 0x2f0)
     vtable t+0x65f4e20 (the wave player class), +0x60 = decoder (Opus, vtable t+0x65f4730)
```

**Resolving a sound handle** (`t+0x4da31b0`):

- The handle is `{u32 gen, u16 idx & 0x7ff, u8 b}`, with bucket `b & 0xf`.
- Check `[pool + bucket*0x8ad0 + (b & 0x10 ? 0x7608 : 0x6208) + idx*4] == gen`.
- The sound is `[pool + bucket*0x8ad0 + 0x8ab8] + idx*[t+0xab73a88]` (stride 0x260), with pool = `[t+0xab73aa0]`.
- **Children are indices into the same bucket's array.**

**What was seen:**

- **Five stations stream at once**, ours (`1f512c01`) and four base stations. Each has exactly one current-track chain ending in **one stereo Opus decoder** (`+0xe0` = 2): our station, pcm source `0x12c`, decoder `0x109bedd60`, xapu stream 70. The two channel sounds name the same pcm source, so a station's track is **one interleaved stereo stream, not two mono decoders**.
- **The chain was stable** over repeated reads. Stations with emitters but no audible use had no decoder.
- **The buffer hook D overwrites:**
  - `connect_input.options = 1`, so bit 4 (deinterleaved) is off: the output is **interleaved float L,R,L,R**.
  - Every radio stream showed `output_bytes = 7680` = 960 frames × 2 ch × 4 bytes: **20 ms per call, 48 kHz**.
  - Between packets the stream sits in state 4 with buffer slot −1 (released). In the hook it is state 5 with a valid slot.
- **The codec is Opus** (from the coordinator's snapshots): Opus decoders went from 30 with the radio off to 45 on a base station and 86 on ours, while XMA stayed at 20.
- **The emitter question is mostly answered.** There is one decoder per station track, not per emitter, and stations with 2 emitters still had one chain. So replacing the station's decoder output covers every emitter of the station [strong inference; confirm with a second car].

**The "is this decoder ours" test for hook D:**

1. **On the game thread, each tick** (radioslot/radioplay already tick there), walk the chain above for our station's object. Do it for `+0x20 → +0x340` (feed) and for `+0x28 → +0x340` plus `+0x20 → +0x348` (silence, in case they hold audio). Publish the decoder pointers in a small atomic array, for example `FEED: [AtomicUsize; 2]` and `MUTE: [AtomicUsize; 4]`. Also publish a generation counter that changes when the feed decoder changes, so the hook resets its cursor.
2. **In the hook:** `if rcx == FEED[..] → write our PCM; else if rcx == MUTE[..] → write zeros; else → nothing`. That is 2–6 relaxed loads and compares, with no memory walk on the mixer thread.
3. **Track change:** the next track's decoder may run 1–2 packets (≤ 40 ms) before the tick republishes. Because `+0x28 → +0x340` is in `MUTE`, a pre-buffered next track is silent rather than leaking the hidden station's own song. When it becomes `+0x20`, it moves to `FEED`.
4. **Guards in the walk:** check every vtable (`t+0x65f9580`, `t+0x65f9010`, `t+0x65f7e20`, `t+0x65f4e20`, `t+0x65f4730`), that the pcm source id is below the pool count, and the sound handle's generation. Publish 0 when anything fails.
5. **Hook arithmetic:**
   - `s = *(i32*)(rcx+0x5b58)`;
   - `e = t+0x9ae8960 + 0x330 + s*12`;
   - `bytes = *(u32*)(e+4)`, `slot = *(i32*)(e+8)`;
   - `ch = *(u8*)(rcx+0xe0)` (2 for radio);
   - `frames = bytes / (4*ch)` (960);
   - `dst = *(u64*)(t+0x9ae98a8) + 0x14000 + slot*0x1e00`;
   - write `frames*ch` interleaved floats, then call the original.

**What the earlier ideas turned out to be:**

- The `t+0x65f4ad0` objects (5 live) are not the link: they hold no pointers to pcm sources.
- A pointer chase does not work, because the sound-to-source link is an id.
- Attribution by tuning is not needed.

### Keeping our songs in step

- **One broadcast per station.** Position = `(clock − epoch) mod playlist length`, as `radioplay::live_position` does now. The clock should be the **game's audio timer** the station's track uses (`[track+0x78]+8` → `t+0x51d3c40`), so pause and slow motion follow the game. It is read on the game thread; the hook only needs the sample cursor.
- **Per decoder:** when a decoder is first seen for our station (the feed generation changes), set its cursor to the broadcast position. Each call then advances it by the 960 frames it consumed. Radio tracks are one stereo decoder (confirmed), so there is no channel alignment to manage. Re-sync to the broadcast when the error passes about 100 ms (for example after a stall).
- **The game's track changes are ignored.** The hidden station's own tracks keep their lengths and schedule, but every decoder of the station gets our broadcast, so the listener hears our songs back to back.
- **At a change, two decoders can run at once** (the ending track and the next one; the second sound handle `+0x348` may be a DJ or intro sound). Feed the broadcast to the decoders of the **current** track's `+0x340` sound only, and **zero** every other decoder of the station. A short silence at a game track change is possible until the next track's decoder starts; the broadcast clock keeps running, so it is a skip, not a drift.
- **Titles and artists** stay as they are today (hooks A, B, C, from `live_position`). They should use the same clock as the audio.

### Audio state (for later)

| What | Where | Evidence |
|---|---|---|
| A station's emitters (car radios, ambient radios) | station object **`+0x354` count, `+0x358` array**. `t+0x245f290` walks them for the one nearest the listener: emitter vtable `+0x40` = position, `+0x30` = entity (its `+0xaf4` interior id). It also checks the record flag bits `0x0c`/`0x30` (locked/hidden) first | [code] |
| Pause | Audio timers `[t+0xa924088]+0x1660`, entry `+0x3030 + id*0x468` (double). `audiopath.py` samples them twice and prints each one's rate; in the pause menu the paused timers show rate 0 | [code]; which id is paused is a live check |
| Media slider | int `t+0x9f15e98`, smoothed float `t+0x759487c` (RADIO.md). With hook D, our audio follows it, so **stop muting it** | [live, earlier] |
| Player in a vehicle | Not located. The current-station native `0x383462bd…` is called by the script with the car handle, and radioplay already sees it | open |
| Ducking (dialogue, phone), muffle outside the car | Not located. They act on voices and submixes after hook D, so we inherit them without finding them | [inferred] |

### Community native names (gta6.gg/natives)

[gta6.gg/natives](https://gta6.gg/natives) is a community list of this game's natives. It uses the same 64-bit ids, but most names were matched from GTA V/RDR3, `_` names are guesses, and there are no descriptions. **Treat these as community names, not verified**, except where our own findings agree.

| Id | Community name | Our finding |
|---|---|---|
| `0xfb9357464d7135ea` | `AUDIO::GET_RADIO_STATION_NAME(int) -> int` | **Agrees.** "Station at index": returns the name label (= station id), or `"OFF"` past the end |
| `0xaf1fe2180e9df134` | `GET_NUM_UNLOCKED_RADIO_STATIONS` | **Agrees.** Returns owner `+0x964`, the visible count |
| `0xb5deb19a5eae58c6` | `IS_RADIO_RETUNING` | not checked |
| `0x0045375eef69681d` | `DOES_PLAYER_VEH_HAVE_RADIO` | not checked; a candidate for "player in a vehicle with a radio" (audio state) |
| `0x3f95236c1750883b` | `GET_PLAYER_RADIO_STATION_INDEX` | not checked; an alternative to `0x383462bd…` for the current station |
| `0x71d163da92244226` | `SKIP_RADIO_FORWARD` | not checked; it moves a station to its next track, which matters for the "game track change" case above |
| `0xb01105c17ba003c5` / `0x3bebaf84185f2dc2` | `AUDIO_IS_MUSIC_PLAYING` / `GET_MUSIC_PLAYTIME` | not checked (score music, probably not radio) |
| `0x6601767feac68c54` / `0x3be0d15fe714b730` | `ADD/REMOVE_ENTITY_FROM_AUDIO_MIX_GROUP` | not checked; the mix-group (ducking/submix) side of audio state |
| `0x45d148872feffa2d` / `0x4cd9d3a92239ca2a` | `ACTIVATE/DEACTIVATE_AUDIO_SLOWMO_MODE` | not checked; slow motion would affect a timer-driven broadcast clock |
| `0x13832a0ba744c884` | `SET_VEHICLE_CONVERSATIONS_PERSIST` | not checked |

**Not in that list:** `0x383462bd52ad0e50` (current station), `0x2698153dbc2b0b9a` / `0x4561e0ba4d1ce9ca` (track title/artist labels), `0x8ba6c1b45c849525` (does the label exist), `0x677ff584ddfb6ef5` (station info), `0x334fa1e99a0a0520` (station-changed event). Our names for them come from this research only.

To check a community name, run `radiofeatures.py --static-only`, find the native's handler, and read it with `dis`, as was done for the two that agree. Then log its arguments live with `radioargs.rs` (`SLOPCAST_ARGS_IDS`).

### Tool: audiopath.py

Path: `apps/slopcast/tools/radio/audiopath.py`. It is read-only (ReadProcessMemory only) and writes `out/audio-path.json`.

| Command | What it does |
|---|---|
| `--static` | Checks the hook-site bytes and signatures in the cached image and lists the three decoder vtables. Tested: both signatures are unique, build OK. |
| *(no options)* | Live snapshot: the Opus connection and its 256-stream table, every decoder by class (Opus/XMA/PCM) with its fields, the Media volume, stations with live sounds (tracks, positions, timers, sound objects, emitters), and the audio timers with their rates. |
| `--chain` | Fast: for each station, the track → sound → pcm source → Opus decoder/stream chain, with channels, state and output bytes. **Tested live.** |
| `--owners N` | Adds the pointer chase and `meeting_points`. This is slow (it did not finish in 10 minutes live), and it is no longer needed: use `--chain`. |
| `--watch S` | Prints the Opus streams that appear and disappear each second. |
| `--station <id hex>` | Limits the station part to one station. |

### What to verify live

1. ~~Codec~~: **done**, Opus.
2. ~~Decoder ↔ station~~: **done**, chain above (`--chain`). One stereo decoder per station track.
3. ~~Interleaving and size~~: **done**, interleaved, 7680 bytes = 960 frames × 2 ch.
4. **Emitters.** One chain per station even with 2 emitters. Confirm with a second car on our station that no extra decoder appears.
4b. **Track change.** Run `--chain` across one of the hidden station's own track changes, to see when `+0x28`'s sound gets a decoder (pre-buffer) and how long the old one runs on.
5. **Pause.** Open the pause menu during `audiopath.py` and see which timer's rate drops to 0. Check that it is the one the station's tracks name (`timer_id`).
6. **Then the hook.** A test build with hook D writing a 440 Hz tone into our station's decoders only. Check that the tone follows the Media slider and is ducked by a phone call, muffled when leaving the car, and placed in the world for other cars.

## Logos that vanish after a tab switch (run 28)

**Symptom.** After Radio → On Demand (or Vehicle) → Radio, our made-up-key logos are blank, and `image_from_key` is never called for them again.

- **Variant A** (alias on Thrillbilly's texinfo): only ours vanish. Its slot reads `+0xc..+0xe = 01 00 00`: requested, not resident, never reloaded.
- **Variant B** (alias on AfroBank FM's texinfo): ours **and** AfroBank's vanish.

### How the menu gets a logo texture [code; names from earlier research]

**1. Request by key.** The **only** route from a u64 logo key to a streaming request is `t+0x7b30(out u16 handle, key, …)` → **`t+0x3e42300(key, flags)`**. It is reached from the stream tick: `t+0x1b2e60` → `t+0x4dab690` → `t+0x4dabf60` → `t+0x7b30`.

- `t+0x3e42300` keeps a **SwissTable keyed by the logo key**: `[t+0x98d26c8]`, count `[t+0x98d26c0]`; slots are `{u64 key, u64 entry}`.
- **Hit:** returns that key's request entry.
- **Miss:** resolves the key with `t+0x3e429b0` (a `tex_find` wrapper) and makes a **new entry** from the pool `[t+0x98d26a0]` with `t+0x513fe10(entry, texinfo, …, missing)`. Unknown keys fall back to the placeholder key **`0xF98C39CA2F0CD62A`**'s entry, flagged missing; that is the gate that kept made-up keys blank before run 20.
- `t+0x7b30` stores the entry's 1-based index as the requester's u16 handle and adds a reference (`t+0x4de7ce0`).

**2. The entry's levels.** Each request entry lives in the per-priority lists (`t+0x98d26a8`, `t+0x98cc2d0`). `t+0x1b2bc0` → `t+0x4f9a3d0` (`tex_mip_job_fill_from_requests_q`) turns them into the job's mip ring, and `t+0x43c50a0` processes the ring. **Each entry keeps its own book of committed levels** (u64: bits 0..2 held, 61..63 wanted) against the texinfo's slot:

- `t+0x43c4850` `tex_mip_commit_levels_q` does `lock inc byte [slot+0xb]` and sets `+0xc`/`+0xe` (at `t+0x43c4c52`).
- `t+0x121c70` `tex_mip_release_levels_q` does `lock dec byte [slot+0xb]`; at 0 it rewrites `+0xe` from the entry and evicts.
- `t+0x122ce0` `tex_mip_residency_update_q` applies the result.

**3. Drawing.** `image_from_key` (`t+0x4037a10`) requests nothing: it draws only if `tex_find(key)`'s slot has `min(+0xc, +0xe) != 0` and a texture.

### Why aliasing breaks [inferred, fits both variants]

- The texture-index alias makes a second key resolve to an existing texinfo, so `t+0x3e42300` creates a **second request entry on the same slot**. The design assumes one entry per texinfo, since keys and texinfos are 1:1 in the game's data.
- While the tab is up, both entries hold levels.
- On teardown both release: `+0xb` reaches 0 and the texture is evicted.
- On rebuild, each entry's own book can disagree with the slot (`+0xb`, `+0xc`, `+0xe` are per slot). No load is issued (variant A: `+0xc` = 1, `+0xe` = 0), and the gate never sees it resident. In variant B this takes AfroBank's real entry down with it.
- The legacy station used the donor key itself (one entry), and never lost its logo.

### Fix options, ranked by risk

| # | Option | Risk | Notes |
|---|---|---|---|
| **1** | **Hook `t+0x3e42300` (request by key): for our keys, call the original with the donor key** (one real key no shown station uses, for example Thrillbilly's `0x4565e7460cd71e92`), so every station of ours shares **one** request entry, exactly like the legacy setup. | **low** | No index writes and no private slots. Streaming sees one entry per texinfo. Our `image_from_key` hook still draws each station's own texture, **if the UI passes its own key to `image_from_key`** (live check 1). |
| 2 | Option 1, and **remove the texture-index alias entries** once option 1 works | lower still | No writes to title tables at all. Needs live check 2: nothing else in the menu calls `tex_find(our key)` directly. |
| 3 | One distinct real donor key per station (logos no shown station uses) | medium | One entry each, no sharing. But there are only a few such keys (Thrillbilly; The Vault while locked). |
| 4 | A private texinfo or slot | high | Slots come from `t+0x55cc180` and are managed by the stream tick and VODKA's replaced mip functions; owning one safely is not possible without taking part in that bookkeeping. **Do not.** |

**Hook for option 1:**

| | |
|---|---|
| RVA | `t+0x3e42300`, `entry* request_entry_by_key(u64 key, u32 flags)`, rcx = key, edx = flags |
| First bytes | `41 57 41 56 41 55` (`push r15; push r14; push r13`): 6 bytes, no branch, nothing branches into them, so `detour_found` can take it |
| Signature (unique) | `41 57 41 56 41 55 41 54 56 57 55 53 48 83 EC 58 C5 F9 7F 7C 24 40 C5 F9 7F 74 24 30 89 D3 8B 15 ?? ?? ?? ?? 48 89 CF 85 D2` |
| Body | `if is_ours(key) { original(DONOR_KEY, flags) } else { original(key, flags) }` |
| Caller | its only caller is `t+0x7b30`, on the stream tick's thread |

The set of our keys is fixed at load: use a sorted array, no allocation, no logging on this path.

### What to verify live

1. With option 1, open the menu, switch tabs several times, and check that our logos come back each time. Also check that each station still shows **its own** logo: radiologohook's per-key counters should show our keys reaching `image_from_key`, not only the donor key.
   - If only the donor key arrives, the UI takes the key from the entry; fall back to option 3.
2. Turn the index alias off with option 1 on, and check that our logos still draw (no direct `tex_find` gate elsewhere).
3. `streamwatch.py --slot <donor slot>`: the slot's `+0xb` should go up and down with the tab, and `+0xe` should come back to its level after each rebuild.

## Station data on disk (2026-12-19)

Read offline from the game files with [openrage](https://github.com/Two-Play/openrage) v0.9.0, which decrypts RPF9 tables with keys taken from `game_scarlett_master.exe` (supported build SHA-256 `e95020b2…a08993`). Only read-only commands (`info`, `ls`, `audio`, `xml`, `extract`) were used. `audio.rpf`'s 103 entries are named by passing candidate paths through `OPENRAGE_GTA6_NAMES` (a list file). The candidates are built from the bank names in `core.metadata.rpf`'s name table: `<bank>`, `sfx/<bank>`, and so on.

| What | Where | Notes |
|---|---|---|
| Menu name/logo entries | `data.rpf/data/audio/radiostationmetadata.#mt` | 24 items: station id twice, a u64 (probably the logo key), a zero. They are the owner's `+0x008` array (24/24). |
| Audio metadata | `audio.rpf/core.metadata.rpf` | 14 chunks (`.bin`) and 4 name tables (`.txt`). The chunk list names them: `music_common:Music` (type `0x56`, the stations' chunk), `game_common:GameObjects`, `sounds_common`, `curves_common`, `categories_common` and others. |
| Station audio | `audio.rpf/sfx/Core.RadioStation.<name>.rpf` | 78 banks, `.awc`, Opus 48 kHz stereo. Many have `_unlockables` and `_hidden` variants. `Core.Speech.Ped.rpf` (13.2 GB) is dialogue. |
| Adding audio | `pack/*/changesets/ccs_*_audio*.meta` | Content packs add `AUDIO_RPF_FILE` entries with `CONTENTS_AUDIO_METADATA` (for example `audio/story000.metadata.rpf`) or `CONTENTS_AUDIO_WAVEDATA` (`audio/sfx/*.rpf`). |

**Chunk layout.** It has the shape of GTA V's `.rel` files: `u32 type`, `u32 data length`, then the data block, which starts with the version word `0x045a88ea`. After the data come:

1. a name table and a second table;
2. the index: `u32 count`, then `{u32 name hash, u32 data offset}` per object;
3. three position lists A, B and C, each `u32 count` + positions. In the sounds chunk, B lists every wave-container hash field (SimpleSound `+2`, 51,813 of them) and C other hash fields, often -1 (138,581). In the music chunk only A is used (2,001);
4. the **reference pool**: `u32 count`, then `{u32 hash, u32 manager mask}`;
5. the positions of **every reference field**: `u32 count` + positions, counted from the start of the file, so each is a data offset + 8.

The music, sounds and chunk-17 files parse to their last byte this way; the other chunk types have other trailers.

**Order rules (checked on all 23 chunks of `core.metadata.rpf` and `story000.metadata.rpf`).** The data block is the version word, then the objects back to back, with no padding. The index is sorted by `(hash & 0xff, hash)`: 256 buckets by low byte, ascending within each. Lists A–C and the reference positions are ascending. The pool follows first use (below). `metawriter.py` rebuilds all of these from objects and writes every standard-trailer chunk back **byte for byte** (12 chunks, up to the 15.5 MB sounds chunk). Story000's own game-objects chunk is the minimal shape a pack needs: empty name tables, no A/B/C lists, just index, pool and reference positions. Its pool points at base objects by hash (2,155 mask-4 refs into core's music chunk, 14 sound refs into core's sounds chunk), so a pack can reuse base categories, tracks and sounds without copying them.

A reference field holds a pool position. That pool entry gives the target's name hash, which is its index key, and a mask naming the manager it lives in: 4 = music (this chunk), 2 = sounds (the `type 0xa6` chunk), 32 = chunk 17 (256, 16 and 64 also occur). At load the title adds the manager in bits 20–23 and the file in bits 24–31 (`t+0x4e66290`). Lookups go through `t+0x4dd3390`, where a key is `(file << 24) | offset`. The class test `t+0x4dd3480` walks a parent table at `0x1461dfb84` (indexed by class + 11), so a class check also accepts subclasses.

**Pool order.** The pool lists each target once, in order of first use: walk the reference fields in file order, and each target not seen before takes the next pool position. Checked on the sounds chunk: all 363,162 reference fields, 198,193 pool entries, none unused and none out of order. A writer therefore adds one `{hash, mask}` per new target and one position per new field.

**Station records** are the class-`0x10` objects of the music chunk (type `0x56`, `000006_….bin`). There are 139 of them, against 141 station objects in memory; the other two probably come from a content pack's `*.metadata.rpf`. The record that station object `+0x360` points to is this object as loaded:

- `+0`: u8 class `0x10`
- `+1`: u32 flags `0xaaaaa0XX`
- `+8`: station id. It is not the object's index key, which is a separate name hash.
- `+0xc`: u32 (1000, 6000 or 17000)
- `+0x10`: f32, -2.0 or 0.0. This is the per-record value the emitter copies, probably a volume.
- `+0x14`: reference to class `0x15` (all records); `+0x18`: class `0x1e` (all); `+0x20`: class `0x03` (the code tests for `0x37`/`3`); `+0x30`: a chunk-17 object.
- `+0x3c`: u32 track-list count.
- `+0x40`: that many 12-byte entries `{ref → track list, u32 -1, u32}`.

Records are 80–272 bytes: hidden ones mostly 92, menu stations 200 and up. The visibility rule gives exactly **22 visible**, all 22 in `radiostationmetadata`. The flag counts are `0x00` ×11, `0x01` ×1, `0x02` ×10, `0x06` ×1, `0x10` ×91, `0x11` ×11, `0x12` ×14, matching memory (93 of `0x10` there).

**Station → track lists → tracks.** `t+0x12df1a0` walks a station's lists. It loops over record `+0x3c`, converts each entry's ref (`t+0x4dd3330`), looks it up in manager 2, requires class `0x11`, then follows the list's `+0x44`, requiring class `0x02`. If that doesn't resolve (`+0x44` = -1), it reads the tracks **inline** instead: a u16 count at `+0x48`, then that many track references from `+0x4c` (`t+0x12df30d`). All 473 entries of the 139 records resolve to class-`0x11` track lists. 272 of the 493 lists use an array and 221 are inline, with 6,126 tracks between them; 89 of the inline lists are in the music category `2be42a81`.

```
station record (0x10)  +0x40[i].ref -> track list (0x11)
track list (0x11)      +0x08 -> track category (0x1c);  +0x44 -> track array (0x02)
                       or +0x44 = -1:  +0x48 u16 count;  +0x4c refs -> track (0x0f), inline
track array (0x02)     +0x08 u32 count;  +0x0c refs -> track (0x0f)
track (0x0f)           +0x08 key;  +0x0c -> sound (class 0x08, sounds chunk; u32 at +15 = length in ms)
                       +0x10 -> track info (class 0x0c; +0x0c the track's name as text, music only)
```

Examples:

- **`5a9bf03c` (hidden):** one list of 25 jazz-funk tracks, `MODAJI` and `ROTATION` among them. Those are the songs heard live on this object (see RADIO.md), which confirms the chain independently.
- **`f3992334` (a menu station):** 6 lists. One is music (31 songs, `ACCUSE`, `BURNING_JUNGLE`, …), two are inline (39 tracks in the root category `949f37d0`, 2 in the DJ-speech category `2bcbae7c`; an earlier reading took them for empty), and three hold nameless clips of 30–66 s, 28–39 s and 6–13 s (probably ads, DJ and idents).
- **`914c61b6` (story-locked):** one 83:34 track, a continuous mix.

**Track categories and the scheduler.** A track list's `+0x08` names its **track category**, a class-`0x1c` object (199 of them, all 32 bytes):

- `+1`: tristate flags `0xaaaaaaaa`.
- `+8`: the object's own name hash. The engine uses it as the key of per-category state tables: a global one at `[0x14ab5cdf8]+0x860`, then the station object's `+0x3b8` (count `+0x3c0`). `t+0x1cb9c0` looks a category up there and asks `t+0x93560` whether it is allowed. If it is not in either table, it is allowed.
- `+0x0c`: -1.
- `+0x10`: parent category (a reference, or -1). Most point at `949f37d0`, which has no parent.
- `+0x14`: 0 or one of a few hashes (`e78e777c`, `5acb1cd1`, `65e3728d`, `4905eabc`).
- `+0x18`: u32 flags. **Bit 0 marks music**: every list with named songs has a category with bit 0 set (values 13, 45), and those categories' tracks have a median length of 204–251 s. Without bit 0 the medians are 11–17 s (values 8, 12, 40, 60: idents and short clips), 38–114 s (44, 46) or 73 s (42). **Bit 1 makes the category's state global** [code]: `t+0xbb1380` returns a state only for categories with bit 1 set, from a table shared by all stations at `[0x14ab5cdf8]+0x848` (count `+0x850`). **Bits 4 and 5 add sound tags** [code]; see "The other category flag bits" below. Bits 2 and 3 have no reader found.

  **The other category flag bits.** The values in the data are 8 (20 categories), 12 (69), 13 (7), 29 (9), 32 (1), 40 (8), 42 (2), 44 (58), 45 (1), 46 (12) and 60 (12): 199 in all. (The 9 categories with 29 and the one with 32 have no station lists.)

  - **Bit 0:** music (above). The queue step also uses it to set the new item's `+0x44`/`+0x45`, which the track copies to `+0x3a3`/`+0x3a4` (cleared when a DJ intro or outro is placed on the track; see "The merge flags").
  - **Bit 1:** state shared by all stations (above). Set only on 42 (news `f2e0deb8`, weather `c72d510d`) and 46 (12 categories).
  - **Bit 2:** no reader found. I scanned every `test byte [reg+0x18]` with bit 2 in the exe (36 sites, none in radio code) and found no dword `test`/`bt` forms. Set on music (13, 29, 45) and most short-clip categories (12, 44, 46, 60). Clear on 8, 32, 40 (the idents `aca2a0c4`) and 42 (news, weather).
  - **Bit 3:** no reader found either. Set on every category but one (`f8bf94e8`, flags 32, one list with no tracks), so it doesn't tell categories apart in this data.
  - **Bit 4: tag `34ae6fc1` on the track's sound.** When a queued track's sound is started (`t+0x245bd0a`, in the station's play step), the game builds the sound's tag list (sound-creation params `+0x344`, count `+0x36c`, at most 10, added by `t+0x52b3020`). The list holds the category's key, then `34ae6fc1` if bit 4 is set, then `5e37182e` if bit 5 is set. The list goes with the sound request through `t+0x149e6e0` (on `[0x14ab5cdf8]+0xb88`), and sound creation `t+0x5292158` copies it into the new sound's tag array after the sound's own name. Bit 4 is set on 60 (`68dcf72c`, the clips the queue step treats specially, and `2bcbae7c`, the DJ-speech category) and on the 9 categories with 29 (music without stations).
  - **Bit 5: tag `5e37182e`**, by the same path. Set on 32, 40 (idents), 42 (news, weather), 44, 45 (`35224942`, a music category of station `bd4f1e73`), 46 and 60. So it marks most non-music categories, but not the short clips with 8 or 12.

  Who uses the tags: the hashes aren't in the exe's strings (plain or partial `joaat`) and don't name objects. `5e37182e` appears once in the metadata, in a chunk-17 class-`0x12` object (`2be12e63`): a u16 count at `+0xf`, then hashes from `+0x13`. That object lists `949f37d0` (the root category), `8d4bd843` and `5e37182e`. `34ae6fc1` appears nowhere in the shipped metadata. Chunk 17 has 531 such objects, and the radio adds other tags the same way (`9b9358ff` at `t+0x245c774`, which has its own class-`0x12` set `fdcad36c`). So the class-`0x12` objects are most likely tag sets that mix rules (chunk 17) match against playing sounds, and bit 5 puts a category's sounds in the same set as the root category's [inferred: the reader of chunk-17 class `0x12` wasn't traced]. For a new category, copying the flags of the base category it imitates keeps these tags.
- `+0x1c`: a **state group** reference or -1 (51 objects, all pointing at `949f37d0`). Both state lookups (`t+0xd6aeb0` per station, `t+0xbb1380` global) key on this category instead of the category itself when it is set [code]. So the 51 categories share one state with the root `949f37d0`, and a condition on the root ("seconds since root") reacts to any of them.

**Category state** [code]. The per-station state of a category (station `+0x3d0`, count `+0x3d8`, keyed by the category's hash, or by its state group's) holds:

- a ring of the most recently played {track list, track} pairs: capacity `+0x10`, count `+0x14`, newest `+0x18`, storage `+0x20`. `t+0xd6af90` pushes a pair unless it is already the newest. A queued item fills it when it is set up (`t+0x11b115d`) and keeps the state at item `+0x310` (the global state at `+0x308`);
- doubles `+0x40` (last start, -1.0 = never), `+0x48` (last end) and `+0x50` (an offset). Class `0x24` reads them;
- a u32 at `+0x60`, read by class `0x23`. Its writer was not found (see below).

The station's table at `+0x3b8` (count `+0x3c0`) maps a category to that station's track lists of it: entries of 16 bytes, each starting with a track list (`0x11`) pointer.

**Track picking** [code], at `t+0x245e9d8` (a sequential pick) and `t+0x1140970` (a random pick). A station's track-list entry (record `+0x40`, 12 bytes) ends with a u32 whose low bits steer the pick:

- **Bit 0, in order:** the next pick is the track after the category's most recent one, wrapping around (`t+0xf3d4f0`). Music categories also play in order when station byte `+0x64f` has bit 0 set. Only one list in the data sets bit 0 (station `52d5c2c4`, music).
- **Bit 1, random start:** a category with no history starts on a random track. Without it, it starts on the **first** track (`t+0x1be0d70`).
- **Otherwise random:** a track that is not the item playing now and is not among the category's last *n* − 2 tracks (*n* = the number of candidates).

The station drives a **category state machine**:

```
station (0x10)  +0x18 -> transitions (0x1e): +0x08 default selector, +0x0c u32 count,
                         count x {category (0x1c), selector (0x1f)}   "after category X, pick with selector Y"
                +0x24, +0x28 -> selectors (0x1f)
                +0x8c.. 8-byte pairs {category (0x1c), rules (0x17 or 0x16)}
selector (0x1f) +0x05 u8 count, then count x {category, u32 n, n condition refs}
condition       one of the classes below; each returns a factor, or -1.0 = "no opinion"
```

`t+0x1cb2xx` finds the current category in the transitions (or takes the default), and `t+0x1cb460` makes a weighted pick from that selector. The result must be a class-`0x1c` category. The station then plays a list of that category.

**How the pick works [code].** `t+0x1cb630` builds the candidates and `t+0x1cb460` draws one:

1. Each selector entry is a candidate if its category is allowed (`t+0x1cb9c0`, see above).
2. Each condition ref is resolved first. A class-`0x05` object is an **if/else switch**, resolved by `t+0x50865c0`, recursively: `+0x08` names a test, `+0x0c` the object used when the test is true and `+0x10` the one used when it is false (-1 = none).
3. `t+0x1cb910` evaluates each condition by its class byte (a jump table for `0x21`–`0x35`, plus `0xc5`). A -1.0 result is skipped.
4. Each factor is multiplied into the candidate's **weight**, unless the condition's flags byte (`+1`) has low bits `01` (flags `0xaaaaaaa9`). Then the factor goes into a second product, the candidate's **others factor**. Evaluation stops early when the weight reaches 0.
5. A candidate is kept only if at least one condition answered and its weight is > 0.
6. Every kept candidate whose others factor isn't 1 multiplies **every other candidate's** weight by it. So an others factor of 0 **forces** that candidate, and 3 makes the rest three times as likely.
7. A weighted random draw (a xorshift on station `+0x618`) picks one candidate.

**Condition classes [code].** The station passed in is the one being scheduled. "Curve" means a curve object from chunk type `0x19`: class 4 is a piecewise-linear curve (`+0x08` min, `+0x0c` max, `+0x10` count, then {x, y} pairs from `+0x14`), class 6 a table (same header, then count values). A table returns entry floor(x), clamped to the table (`t+0x4da0d30`). x can also be clamped to [min, max] first, when a runtime flag is set (`t+0x4d9ff70`).

| Class | Body after `+8` | Returns | Used |
|---|---|---|---|
| `0x21` | f32 | the constant (1.0, 1.5, 0.8, 0.5, 0.25, 0.1, 2, 0) | 29 |
| `0x23` | category, curve | curve(the u32 at state `+0x60`: **plays in a row of the category's state group** [inferred, see below]) | 17 |
| `0x24` | category, curve | curve(**seconds since the category last finished playing**; 0 while it plays) | 14 |
| `0x25` | f32 a, f32 b | a if any entry of the news track table (below) has flag bits `11`, else b | 1 |
| `0x26` | f32 a, f32 b | a if this is the station the player's radio is on (player entity `+0x1c0`), else b | 1 |
| `0x27` | curve | curve(the **game-clock hour**: a global at `0x14ab5cdd0`; the curves step at 6, 7, 12, 17, 21 and 24) | 19 |
| `0x28` | item (`0x1d`), curve, f32 | curve(seconds since that item last played, from the station's 16-entry history at `+0x4e8`, newest at `+0x64d`); the f32 if it's not in the history | 4 |
| `0x29` | item (`0x1d`), a, b | a if that item is playing now (or is the newest in the history), else b | 1 |
| `0x2c` | category, a, b | a if station `+0x370` is that category, else b (-1 if `+0x370` is empty). See "The category picker" below | 1 |
| `0x2d` | category, a, b | a if the station's **newest queued item** has that category (player `+0x2f0`), else b | 19 |
| `0x2e` | category, a, b | a if the item queued **after the current one** has that category, else b | 22 |
| `0x31`, `0x32` | category, a, b | a if the category's **most recently played track is the last track of its track list** (`t+0x1cc330`, `t+0x56ab1e0`), else b. -1 if the category has no state; b if it has played nothing yet | 30 |
| `0x34`, `0x35` | ref (`0x38`) or -1, a, b | a if the **current** (`0x34`) or **next** (`0x35`) track is **by the DJ** (one of a class-`0x38` DJ's artist entries), else b. With no ref (-1), the station's DJ (record `+0x1c`). See below | 1 each |
| `0xc5` | f32 a, f32 b | a if a **DJ line overlaps a song boundary**, else b. Flag bits 2–3 = `01`: a DJ outro line runs past the end of the playing track. Bits 4–5 = `01`: a DJ intro line starts before the next track does. Either one is enough (`t+0x1cc5c0`) | 3 |
| `0x22`, `0x2a`, `0x2b`, `0x2f`, `0x30`, `0x33` | | handled at `t+0x245a500`… but no selector uses them | 0 |

The station keeps its queued items as a list at `+0x18` (count `+0x14`): the first one is playing, the second is next, the last is the newest. Each item's `+0x2f0` is its category and `+0x80` its start time. The test class `0xc4` used by the `0x05` switches holds a count and that many track (`0x0f`) refs. It is true if one of them has flag bit 0 in the news track table (next paragraph); with no refs, if any entry has flag bits `11`. The only `0xc4` in the data has no refs.

**The news track table.** The radio manager (`[0x14ab5cdf8]`) keeps one table of tracks shared by all stations: an array of 8-byte entries {u32 track (`0x0f`) hash, u8 flags} with capacity `+0x878`, count `+0x87c` and data `+0x880` (lookup `t+0x245b5d0`, a linear search on the hash). A ring of entry pointers sits next to it: capacity `+0x888`, count `+0x88c`, head `+0x890`, storage `+0x898`. It is the pool of news bulletins:

- When the station's next category is the news category `f2e0deb8`, `t+0x245e918` takes the track from `t+0x245ec80` and not from the category's own track list. That function first checks that `f2e0deb8` is in the manager's global category map (`+0x860`/`+0x868`, `t+0x245f0f0`). If the ring holds anything, it plays the newest ring entry. Otherwise it picks a random entry with bit 0 set and skips any that `t+0x141140bb0` reports as recently played.
- Bit 0 means the bulletin is available. `t+0x24629c0(mgr, hash)`, reached from native `0xdb74d23e4e9a5483(track)` (handler `t+0x4bfa780`, wrapper `t+0x4bfb010`), sets it. If the entry also has bit 1, it appends the entry to the ring unless it's already there. `t+0x2462c00`, reached from native `0xb678156c2721af31(track)` (handler `t+0x4bf6d20`, wrapper `t+0x4c05e20`), clears bit 0 and takes the entry out of the ring (`t+0x245b600`).
- Bit 1 marks a story bulletin that should play first. It comes from the track's list when the table is filled (next paragraph). Condition `0x25` asks whether any entry has both bits, meaning an available story bulletin is waiting. That is the "flagged track pending" case in the selector that forces `f2e0deb8` five minutes after the last bulletin.
- The save game copies each entry's flags and the ring (`t+0x2462040` writes them, `t+0x2462748` reads them back). Loading only restores flags on entries that already exist, matched by position, and rebuilds the ring by hash. So the entries exist before any save loads.
- The reset `t+0x2430090` empties the array and the ring. It then runs `t+0x2430230`, which takes a pending list of track-list hashes (`0x1475a0e40`, count `0x1475a0e3c`), sets each list's state back to `01` (held back, the shipped default) and empties the list.

The two-argument natives next to these (`t+0x4bfafe0`, `t+0x4c05df0`) take (station, list) and hold back or release a track list (next section), not an entry of this table.

**What fills it.** `t+0x1d8f610` fills the table when the radio manager starts (called from `t+0x5b781f0`), after the reset has emptied it. It also refreshes every station's hold-back bitsets from the list flags (`t+0x15222b0`).

1. It looks up the news category `f2e0deb8` in the manager's global map (`+0x860`/`+0x868`, `t+0x2427070`). The value is the same {+4 n, +8 lists (16 bytes each), +0x10 bitset, +0x20 enabled} block the stations use, holding every track list whose category (`+0x08`) is `f2e0deb8`.
2. `t+0x1522400` sets bitset bit i when list i has state `01` (flags `& 3`).
3. `t+0x1d29250(category, &mgr+0x878)` walks the lists. For each one it resolves the track array (`+0x44`, class `0x02`, `t+0x1d29560`) and appends one entry per track: the track hash (`+0x08`) and flags built from the list:
   - bit 0 is set unless the category's `+0x20` byte is 1 and the list's bitset bit is set. So with the bitset in use, tracks of a state-`01` list start switched off, and a script must switch each one on (`t+0x24629c0`);
   - bit 1 is set when the list's flags `& 0x3000` are `0x1000` (`t+0x5abef10`).

In the data the news category has three lists, and none of them is on any station:

| list | flags (low 16 bits) | state | bits 12–13 | tracks |
|---|---|---|---|---|
| `5e40d848` | `8000` | 0 | 0 | 130 |
| `1023b7bd` | `8001` | 1 | 0 | 0 |
| `9217cccd` | `9001` | 1 | 1 | 0 |

So the table starts with 130 entries, all flagged `01`: plain bulletins, available from the start, picked at random. The story list `9217cccd` is the one whose tracks would get bit 1 and start switched off. It's empty in this build, so the ring stays empty, condition `0x25` is never true, and the forced-news branch of the selector never fires with the shipped data. Its tracks would probably come from metadata not in `audio.rpf`, such as a later update [inferred].

**The block's `+0x20` byte** is 1 everywhere I can see it set, and nothing sets it to anything else:

- The block's constructor `t+0x364fab0` (0x28 bytes: `+0` u32 0, `+8`–`+0x17` zero, byte `+0x18` 0, byte `+0x20` 1) sets it to 1. That constructor is reached only through a generic type registry (`t+0x364fa70`, registered at `t+0x58ac7c0`), with no direct caller.
- The reset `t+0x2430e90`, used on every global-map block when the manager resets, empties the block and sets it back to 1.
- I found no code that stores 0 to it. I checked the radio code, the station code at `t+0x1500000`–`t+0x15b0000`, the targets of every native that loads the manager, and the code around the 0x28-byte allocations.
- Every reader treats 1 as "use the bitset" and anything else as "no list counts": the station test `t+0x2461e20` returns false unless it is 1, and the news fill reads the bitset only when it is 1.

So for the news category the byte is 1 and the bitset is in use [inferred: no live read]. A list in state `01` therefore has its news tracks start switched off. That is consistent with state `01` meaning held back (next paragraph). With the shipped data it makes no difference, because the only news list with tracks is in state 0.

**List state `01` means held back.** A track list's state (flags `& 3`) is `01` when it ships held back and `00` when it can play:

- **Normal play skips it.** When a station builds its next item, `t+0x245e8xx` collects the chosen category's tracks through `t+0x245efc0` → `t+0x245f090`. That walks the category's block (station map `+0x3b8`, or the global map) and skips every list whose bitset bit is set, gathering tracks only from the others (`t+0x1d29560`). The bitset is refreshed from the list states (`t+0x15222b0`), so a list in state `01` contributes no tracks. The news fill does the same: its tracks start switched off.
- **`01` is the shipped default.** The release `t+0x2461ab0` (native `0x244be52884a66c63`) changes a list from `01` to `00` and records its hash in a pending list (`0x1475a0e40`, count `0x1475a0e3c`). `0x22d9b7eec3d13712` (`t+0x24618b0`) changes `00` back to `01` and drops the hash from that list. The manager reset (`t+0x2430230`) sets every list in the pending list back to `01`. So releases are undone when the manager resets, and `01` is the state the data ships with. The save game doesn't re-apply them (next paragraph). For stations other than `0x48548c26`, the same two functions set (`t+0x2461a50`) or clear (`t+0x2461cb0`) the list's bit in the station's block.
- **In the data,** 94 of the 493 track lists ship in state `01`. They sit in categories `2be42a81` (39 of 157), `2bcbae7c` (17 of 29), `3db61da5` (20 of 20), `20e2bcb0` (14 of 14), the news category (2 of 3), `ff61943e` (1 of 12) and `d4f555bd` (1 of 7). The special station `0x48548c26` has no lists in the data, so the 11 lists the menu script asks about must be added at run time.

**Releases are not saved.** The radio's save block is written by `t+0x2461f90` and read by `t+0x24626a0`, which are hooked into the save system through `t+0x2881ec0`/`t+0x2881ed0` (pointers at `0x1462fba08`). It holds:

- the news table's flag bytes, which are restored only onto entries that already exist, by position;
- the news ring, by track hash;
- for each station that isn't flagged `0x10` in record bits 4–5 (`t+0x2460180`): its id, `+0x624`, the current item's category and track, the play position as a fraction, the per-category play histories (`t+0x24607d0`) and a 10-entry history at `+0x130` (`t+0x2460620`). On load, the resume track is looked up with the same hold-back filter as normal play (`t+0x24608f0`).

It holds no list state, no pending list and no hold-back bitsets. The only other code that touches the pending list is its static destructor (`t+0x23faf80`).

Meanwhile the manager reset `t+0x2430090` puts released lists back to `01`. It's called from `t+0x242f7d0`, which runs from the audio system's shutdown function `t+0x242ef70` when its mode argument is 8. That function is the audio system's shutdown function (system hash `fc9e83f2`). It's registered for shutdown modes 8 (`t+0x58a113e`) and 1 (`t+0x58a1f1c`). Its mode-1 branch is the other one, so mode 8 is the only branch that resets the radio.

**Mode 8 is the session shutdown** [strong inference]. The registration code (`t+0x1bb1c30` registers a shutdown function and ORs in the current shutdown mask at `0x147127468`; `t+0x1bb1cf0` does the same for init with mask `0x147127464`) gives these counts:

| list | mask | systems |
|---|---|---|
| shutdown | 1 | 236 |
| shutdown | 8 | 233 |
| shutdown | 4 | 101 |
| init | `0x20` | 214 |
| init | 8 | 68 |
| init | 4 | 36 |
| init | `0x10` | 8 |

- Shutdown 1 is the core shutdown at exit: nearly everything, and the audio function's mode-1 branch tears down its core pieces.
- Shutdown 8 also stops nearly every system (233 of 236) but leaves the core alive, so it can run again. That is what a session shutdown looks like.
- The audio system's init function `t+0x24269b0` is registered for init mask `0x20` (`t+0x58a26f4`), and its `0x20` branch is the one that starts the radio manager (`t+0x5b781e0` → `t+0x1d8f610`, which rebuilds the news table and the hold-back bitsets). It mirrors the shutdown-8 branch step for step: the same objects at `0x14aa46bb0` and `0x14a9f69e0`, then the radio manager. Init `0x20` is the largest init list (214), the session init.
- The radio save loader puts the news flags onto entries that must already exist, so the radio's session init has to run before a save is applied. That fits a load running shutdown 8 → init `0x20` → restore.

This build's numbering isn't GTA V's: init uses masks up to `0x20`. So the reading comes from the shape of the lists, not from a known enum. I didn't find the dispatcher that runs the lists: the registry at `0x147127470` is only read where it's built. So which events run shutdown 8 is still inferred: a save load and a return to the menu are the likely ones. For stations other than `0x48548c26`, a release only cleared a bit in the station's block. The manager init rebuilds those blocks from the list states (`t+0x15222b0`), so that release is lost too.

So a release lasts only until the session ends. Whatever released a list has to call `0x244be52884a66c63` again after a load, presumably from the story script's own saved progress [inferred]. A hold-back (`0x22d9b7eec3d13712`) doesn't go into the pending list, so it survives the reset until the metadata is reloaded.

So the natives' names in this doc are swapped from before: `0xf1fd815062f68265` asks "is it held back" and `0x22d9b7eec3d13712` holds a list back. The news reading fits too: a story list ships held back, and a script releases its bulletins one by one.

**What the class-`0x23` counter counts [inferred].** The handler reads a u32 at state `+0x60` (`t+0x1cbf80`), and the state is keyed by state group (above). Every byte-pattern search for its writer came up empty: dword stores, increments, and the state's constructor (its `-1.0` initial times). So the meaning rests on how the data uses it. It is the number of items of that state group played in a row, reset when another group plays:

- All 17 uses index small integers (tables over 0–4, steps at 2 or 3).
- After the root group (`949f37d0`), selector `55c73629` offers root again with weight `count -> 1 1 0` and an ident with `count -> 0 0 1`: one more root item, then an ident. That only works if the count restarts: a lifetime count would lock the station onto idents, and a count since the category last played would always read 0 right after it.
- The music entries (`2be42a81`) put tables such as `0 0 1 2`, `0 0 0 3` and `0 0 1` into the others factor: a minimum of two or three songs in a row before anything else may play. This matches how the stations sound.
- One use (`eb15143a`, music) gives the count a seconds curve (0 until 2,700). On a small count it always returns 0, which probably makes it a copied curve.

**Class `0x31` in use: shows in parts.** Only two stations use it, `8aa15692` and `cbca9aa8`, on 15 categories with flags 44. Each category holds one list of 2–8 long tracks (1–10 minutes each): the parts of a show. Every use is a complementary pair in the selector that runs after the show:

```
after show X:  if X just played the last track of its list -> category A   (cbca9aa8: a 20-clip pool)
               else                                        -> category B   (a 3–5-clip pool)
B -> ... -> X again (the next part)          A -> ... -> the next show
```

On `8aa15692`, for example: after `fd79e36e`, the break `128f946f` → `f0d8c562` → `31a3e7e4` → `fd79e36e`; after the last part, `67e94132` → `eb01fd03` → `8745faec` → … So a show plays part, break, part, break… until its final part, then the station moves on. These lists have neither steering bit set. A show therefore starts on its first part, but the later parts are drawn at random (never the part just played). "Last" means last in the list, so with 3 or more parts a show can end before every part has played [inferred from the picker].

**The category picker and the station fields around it [code].** `t+0x1cb250(station)` chooses the next category (called from `t+0x245dedf` when no track is forced):

1. If station **`+0x368`** is set, it returns that category and clears the field: a **one-shot forced next category**.
2. "Previous" is the category of the newest queued item (`t+0x5103000`, item `+0x2f0`). With no item it starts from scratch.
3. If byte `+0x651` is 1, it returns the root `949f37d0`.
4. Otherwise it reads the transition table (class `0x1e`) from **record `+0x18`, through station `+0x360`**. This confirms that `+0x360` is the station record. It takes the "after" entry for the previous category, or the default selector, and draws from it (`t+0x1cb460`).
5. The fallback is the music category `2be42a81`, also used when the draw gives nothing.

Nearby fields: `+0x388` is a **forced next track** (`t+0x245deaa`: used once, then cleared), and `+0x5e8`… is a queue of requested tracks. Byte **`+0x650` freezes** the station: its clock `+0x3a8` only advances while the byte is clear (`t+0x243d2d0`), and two station natives set and clear it (`t+0x5cab390`, `t+0x5caaca0`). Byte `+0x652` is set by a station native (`t+0x4c02d20`), and the picker passes it on.

**Station `+0x370`** is a category pointer: `0x2c` compares it with a resolved class-`0x1c` object. Only one `0x2c` object is used, `a9fb82f0` (`c72d510d`, the weather category whose lead-in is `DJ_TO_WEATHER`, `0 : 1`). It sits in the DJ outro selectors (record `+0x28`) and removes the weather line `3f7364c0` while `+0x370` is the weather category. The same selectors also remove it when the item after the current one is weather (`0x2e`), so `+0x370` is probably a category that has been decided but not queued yet, such as a forced or scheduled weather report [inferred]. The other two `0x2c` objects (`40463b33`, `231fb6b6`) are not referenced. **No writer was found.** I checked the 182 direct 64-bit stores to `[reg+0x370]` in the exe, indexed and vector stores over it, the picker and its caller, and the 34 callers of the station lookup `t+0x9c9040` (the native handlers) with the station methods they call. So `+0x370` is either written by a copy those patterns miss, or never set in this build, which would make `a9fb82f0` dead.

**Classes `0x34`/`0x35`: the DJ's own songs [code].** The handlers (`t+0x1cc060` for `0x34` on the current track, `t+0x1cbfa0` for `0x35` on the second one) call `t+0x149dcc0(dj, item)`. It takes the item's track (`+0x2f8`), resolves the track's `+0x10` as its **track info** (class `0x0c`), and returns true if one of the info's artists is one of the DJ's:

- **Class `0x07` is an artist:** 76 bytes, an upper-case name from `+5` (`FLEETWOODMAC`, `STEVIENICKS`, `BURNABOY`), then a ref at `+0x48`. There are 863.
- **Class `0x0c` track info** (all 804) holds the song name from `+0xc`, then at `+0x60` a u8 count and from `+0x64` 8-byte entries {artist ref, 0}. `BIG_LOVE` lists Fleetwood Mac and Stevie Nicks; `BILLS_PAID` lists five artists. These are the song's artists, featured ones included.
- **Class `0x38` is a DJ (host):** `+8` a ref to the DJ's **voice** (see below), u16 count at `+0xc`, then artist refs from `+0x10`: the artist names the DJ records under. There are 20, one per DJ voice. The comparison goes through the artist objects (`t+0x4dd3550(…, 7)`), not the raw refs.

When the ref is -1, `t+0x149dbd0` uses station `+0x360`'s `+0x1c` instead. That field fits the station record (class `0x10`) exactly [inferred: `+0x360` is the record]: on all 18 menu stations with DJ selectors, record `+0x1c` is a class-`0x38` DJ or a selector over DJs, the two cases the code takes (a selector is drawn with `t+0x1cb460`). So **record `+0x1c` is the station's DJ**. Several are artists hosting their own show: `f3992334` Burna Boy, `cbecb4f9` PinkPantheress, `5869fb39` Slayer, `89290e4e` Robyn, `1e46dd6f` Gloria Estefan, `bd3ee99f` Keith Richards/Buddy Guy, `c93a6878` Fleetwood Mac/Stevie Nicks. Six stations (`a9a65866`, `f2082835`, `ef31c3e4`, `f7aa5da0`, `52d5c2c4`, `6c585bec`) have a DJ with no artist entries, so the tests never pass there. `bd4f1e73` and `0d1d1def` switch DJs by show: `bd4f1e73`'s selector `2b1f7fa5` gives the TLC DJ when the music category `2be42a81` is queued and another DJ (voice `b895d22d`) for `d4f555bd`; `0d1d1def`'s `cf5dff53` switches between Randy Brecker/Stanley Clarke and Yussef Dayes.

Only two such objects exist, both with no ref and `a : b` = `0 : 1`, so they mean "not when the song is the DJ's own":
- `d0220db2` (`0x35`, next track) is in every station's **DJ intro selector (record `+0x24`)**. It removes the general, time-of-day and weather intros and leaves `14398f13`, the intro written for that song. Before an artist-DJ plays one of their own songs, they only talk about that song.
- `256b6d8d` (`0x34`, current track) is in every station's **DJ outro selector (record `+0x28`)**. It removes the general outro `8c521f20` after the DJ's own song.

The intro/outro naming follows the conditions each selector uses (`+0x24`: newest queued item and next track; `+0x28`: item after the current one and current track) and the contexts below.

**What the class-`0x1d` DJ items play [code].** A DJ line is a **speech context**: a hash looked up in the DJ's voice. `t+0x1f743c0` resolves the selector's pick to a class-`0x1d` item; `t+0x2459d50` stores it at line `+0xd0` and calls `t+0x245a1a0` for its context (line `+0x11c`), then does the same for the item's parent (`+0x10`, stored at `+0xd8`/`+0x120`) as a fallback. The line's voice is at `+0x118` (`t+0x2459cc0`: the DJ's `+8` ref). The 8 items (20 bytes: `+8` own key, `+0xc` context hash or 0, `+0x10` parent):

| Item | Plays | Context |
|---|---|---|
| `e1ff3928` | general intro | `+0xc` = `DJ_INTRO` (needs request byte `+0x126`) |
| `8c521f20` | general outro | `+0xc` = `DJ_OUTRO` (same) |
| `14398f13` | intro for the coming song | `"DJ_INTRO_<song>"`; the song is the second track when line byte `+0x135` is set, else the newest track when `+0x136` is set |
| `a838719f` | outro for the song just played | `"DJ_OUTRO_<song>"`, same rules |
| `826c1fd1` | time of day | the game hour (global `0x14ab5cdd0`) against four ranges from tables at `0x1475a0cd8`…: `DJ_TOD_MORNING`, `DJ_TOD_AFTERNOON`, `DJ_TOD_EVENING`, `DJ_TOD_NIGHT` |
| `3f7364c0` | weather | `DJ_WEATHER_BAD` when the float at `0x14ab46204` is ≥ 0.05 [inferred: rain level]; else `DJ_WEATHER_GOOD` when two weather-type weights (`t+0x181cba0`) are above 0 and the hour is 9–15 |
| `a69cd028` | lead-in to the next category | the next queued track's category (item `+0x2f0`) `+0x14` hash: `DJ_TO_ADS`, `DJ_TO_NEWS`, `DJ_TO_WEATHER`, `DJ_TO_TALK`, `DJ_TO_DAY`, `DJ_TO_NIGHT` |
| `737dad87` | base, parent of the five without `+0xc` | swapped for a fixed item (globals `0x1475a0bec` / `0x1475a0bf0`) when byte `+0x135` / `+0x136` is set |

**Context names [code, data].** Speech contexts use hash namespace `0x12`, whose function (`t+0x115a90`, registered in `t+0x5c34fd0`) is **joaat without the final mixing step**: lower-case, `\` as `/`, then per byte `h += c; h += h << 10; h ^= h >> 6`. `audiometa.py` has it as `pjoaat`. Plain joaat matches nothing, which is why the names stayed hidden. With it, every fixed context above has a name, found by guessing and by a meet-in-the-middle search over the exe's words (each step of partial joaat can be undone). `<song>` is the **track-info name** (class `0x0c` `+0xc`, e.g. `DJ_INTRO_BIG_LOVE`). `t+0x18d1880` gets it from the playing sound; the matches show it is the same name. The name field is 64 bytes (`+0xc`…`+0x4c`); the longest is 61 characters (`SymphonyFM_Sibelius_SymphonyNo5E_Flat Major_IIIAllegroMolto`, whose intro and outro are in Symphony FM's voice). Those two patterns account for every context in 16 of the 20 DJ voices.

**The sound name is `<station path>/<track-info name>` [data].** The track's sound ref (track `+0xc`) is the full joaat of that path. Because joaat can be undone step by step, stripping `/<name>` from each sound hash leaves a single state per station: 31 of 31 tracks on `f3992334`, 52 of 52 on `c93a6878`, 71 of 71 on `89290e4e`, 13 of 13 on `52d5c2c4`. So a guessed name for a track without track info can be checked against its sound hash.

**Ten contexts are still unnamed:** `07446606` (`620243f2`, `6f87fa3e`, `8dd717b4`, `b0bc79e3`), `3568b91a` (`1e438e9a`, `c838e3c8`), `e1a20dbe` (`899cdc97`, `ab62ff65`), `408911e4` (`1b07ed3e`, `f901e566`). Each has 1–2 lines. They are most likely song intros and outros for songs with no track-info record [inferred]. Three of these stations have exactly one song-list track without track info, and each voice has two unnamed contexts:
- `c93a6878`: track `bfb6f8e7` (sound `97ee6861`), sorted between `RIGHT_DOWN_THE_LINE` and `ROCK_N_ROLL_FANTASY`;
- `89290e4e`: track `34674773` (sound `8d6b3e06`), between `TURN_ME_ON` and `WANDERLUST`;
- `52d5c2c4`: track `464a8d49` (sound `8ae0c7f2`), between the Debussy and Handel pieces (so `symphonyfm_<composer D–H>_…`).

JT's station `a7e557a1` has no track info on any of its lists, and its song intros name songs from other stations. Its four unnamed contexts would be two more songs. These searches found nothing: meet-in-the-middle over the exe's words, all strings in the metadata, the track-info and artist vocabulary, and hand-written title guesses, each checked against the sound hash and the voice. Recovering the names needs the song titles.

**The voices** are in the speech chunk (metadata chunk 10, type `0x12`, 897 voices): a voice is a u32 count, count × {u32 context hash, u16, u16 line count}, then a u32 0. The 20 DJ voices hold the contexts above with 3–54 lines each, plus 10–71 song intros and 7–72 song outros (Burna Boy's voice: 25 intros, 26 outros). Category lead-ins: `DJ_TO_NEWS` (category `f2e0deb8`, 18 voices), `DJ_TO_ADS` (31 categories including the root `949f37d0`, 18 voices), `DJ_TO_NIGHT` (6 categories, 4 voices), `DJ_TO_DAY` (4 categories, 2 voices). `DJ_TOD_NIGHT`, `DJ_TO_WEATHER` (`c72d510d`) and `DJ_TO_TALK` (`ff61943e`, `d3f02d44`) are in no DJ voice. Where a voice lacks a context, the line has nothing to play [inferred].

**Class `0xc5` and DJ lines [code].** A station's item list holds two kinds of item. Type 1 is tracks: the first one plays, the second is next. Type 2 is DJ lines: each plays a class-`0x1d` item (item `+0xd0`), picked by the station record's selectors at `+0x24` (intro lines) and `+0x28` (outro lines). A DJ line is placed against a track's **intro or outro window**. The windows come from a class-`0x13` object named `RTDJ_<track id>`, whose keys are `joaat` hashes of `intro_start`, `intro_end`, `outro_start` and `outro_end`, in ms. They are stored at track item `+0x374`/`+0x378` and `+0x37c`/`+0x380` (`t+0x11b12d7`). A missing intro start counts as 0, and a missing outro end as the track's length. A line set up against the next track's intro gets item byte `+0x125`, and one set up against a track's outro gets `+0x126` (`t+0x1168a50`, `t+0x11b1900`). Item `+0x80` is the start time on the station clock (`t+0x11b0ae0`), and `t+0x1179a0` gives the clock clamped to the item's span. `0xc5` then tests:

- **Outro overrun (bits 2–3):** the newest live outro line's clamped time is later than the playing track's, both > 0. So the line is still going after the song has ended.
- **Early intro (bits 4–5):** the newest live intro line starts before the next track, both start times > 0.

The three objects: `0071228c` (both tests, 1 : 0) and `0c75fd41` (both tests, 0 : 1) form pairs in nine selectors. `f42bd856` (outro only, 0 : 1) appears in the DJ-line selectors `9d29cdc8` and `0c15fbf2` (station `+0x24` on eight stations) and gives every DJ item weight 0 while an outro line runs past its song: no new line until the last one is done. The nine paired selectors choose between a class-`0x16` object and a class-`0x3` object. Class `0x3` is a weighted list ({ref, f32 weight} pairs, often all 1.0), so a random pick. Class `0x16` (252 bytes) holds values that look like a **transition**: 1,000 ms times, 0.71 gains (equal power), 24,000 Hz filter tops, -100 dB floors [inferred]. One of them, `b753f2c3`, is what the class-`0x17` table `5c8393b3` gives for the music categories `2be42a81` and `d4f555bd`. The reading: when a DJ line overlaps the song change, the station uses one fixed transition, and otherwise a random one from a set. Class `0x17` maps category → `0x16` / `0x3` / `0x1f`, which fits a per-category transition table [inferred].

**Station `f3992334`, decoded.** The default selector, also used after music:

```
music     2be42a81: count(music) -> table 0 0 1 2           as others factor
root      949f37d0: secs since root -> 0 until 480 s, 1.2 at 640 s, 3 at 800 s
f2e0deb8:           player tuned here ? 1 : 0
                    if a flagged track is pending:  secs since f2e0deb8 -> 1 until 300 s, then 0   (others factor)
                                                    secs since f2e0deb8 -> 0 until 300 s, then 1
                    else:                           secs since f2e0deb8 -> 0 until 3600 s, then 1
68dcf72c:           secs since 68dcf72c -> ~0 until 500 s, up to 3 at 800 s;  x 1.5
2bcbae7c:           x 1.5;  secs since 2bcbae7c -> ~0 until 1200 s, up to 4 at 1800 s
aca2a0c4:           x 1;    secs since aca2a0c4 -> 0 until 300 s, then 1
after aca2a0c4 / f2e0deb8 / 2bcbae7c: always music (or aca2a0c4 after f2e0deb8)
after 68dcf72c: music, or aca2a0c4 x 0.1 if 300 s have passed
```

In words: after zero or one song, the music entry's others factor of 0 forces another song. After two the pick is even. After three the clips are twice as likely, unless the table input is clamped to its max of 2 (see the curve note above), in which case the pick stays even. Idents (`aca2a0c4`) wait at least 5 minutes. The two longer clip types wait about 8 and 20 minutes and then grow more likely. `f2e0deb8` plays only while the player listens. It is forced 5 minutes after the last one when a flagged track is pending, which fits a news bulletin about a story event [inferred]. Otherwise it plays at most once an hour.

On menu station `f3992334`, the categories are:

- `2be42a81`: music, flags 13. This station has no `+0x50` default (-1). 95 of the 139 stations name one, usually this category.
- `aca2a0c4`: flags 40, clips of 6–19 s, probably idents.
- `68dcf72c`: flags 60, clips of 7–66 s.
- `f2e0deb8`: flags 42.
- `2bcbae7c`: flags 60, with no tracks in any list. It probably plays DJ speech from elsewhere.
- `949f37d0`: the root.

For a new station: give its music list category `2be42a81` and copy a base station's transitions. It then follows the same music / ident / clip rotation, with the same timing. The categories' names are still unknown: no name table holds them.

**Sound → wave bank.** The sounds chunk uses GTA V's sound type numbers: `0x08` StreamingSound, `0x06` WrapperSound, `0x0c` SimpleSound, `0x0e` RandomizedSound.

**Sound header.** Every sound object opens with the same header, read by `t+0x4ed7230` into a settings block:

1. `u8 class`, then a `u16` mask M.
2. If M bit 0 is clear, there is no header and the class-specific body starts at `+2`.
3. If it is set, one mask byte follows for each set bit 1–11 of M, in bit order. Bits 12–15 are unused.
4. Then, group by group and bit by bit, one field for each set bit of that group's mask byte.

The table below lists each group's eight fields as size and settings offset. The names follow GTA V's header order and the value ranges. Pan and speaker mask are confirmed (see *Channel sound*); a `?` marks a weaker guess.

| Group (M bit) | bit 0 | bit 1 | bit 2 | bit 3 | bit 4 | bit 5 | bit 6 | bit 7 |
|---|---|---|---|---|---|---|---|---|
| 1 | u64 tristate flags, 2 bits each (`0b10` = not set) | u32 flags | s16 volume, mB | u16 volume variance | s16 pitch, cents | u16 pitch variance | u16 | u16 |
| 2 | u16 **pan, degrees** | u16 pan variance (360) | u16 pre-delay, ms | u16 pre-delay variance | u32 start offset | u32 start offset variance | u16 attack, ms | u16 release, ms |
| 3 | u16 doppler factor? | u16 | u32 category hash | u16 low-pass cutoff, Hz | u16 low-pass variance | u16 high-pass cutoff, Hz | u16 high-pass variance | u8 |
| 4 | u32 volume curve hash | u16 volume curve scale | u8 volume curve plateau | u16 | u16 | u32 | u8 **speaker mask** | u8 effect route? |
| 5 | u8 | u32 ×7 (hashes) | | | | | | |
| 6, 7 | u32 ×8 (hashes) | | | | | | | |
| 8 | u32 ×4, then u16 ×4 | | | | | | | |
| 9 | u16 | u16 | u16 | u16 | u16 | u8 | u16 | u8 |
| 10 | u16 ×8 (bits 1 and 4 often 23,999: a filter's top frequency) | | | | | | | |
| 11 | u16 | u16 | u32 | u16 | u8 | u32 | none | none |

Settings offsets, groups 1–4 in bit order: `+0x0e +0x16 +0x1a +0x1c +0x1e +0x20 +0x22 +0x24`, `+0x26 +0x28 +0x2a +0x2c +0x2e +0x32 +0x36 +0x38`, `+0x3a +0x3c +0x3e +0x42 +0x44 +0x46 +0x48 +0x4a`, `+0x4b +0x4f +0x51 +0x52 +0x54 +0x56 +0x5a +0x5b`. Groups 5–11 continue packed from `+0x5c` to `+0xfd`; `audiometa.py` has the full table.

Checked on the sounds chunk: 104,214 of the 241,999 objects have a header. With it, every object of all classes but `0x53` (247 objects, another layout) parses within its length. The class bodies come out regular: channel sounds 13 bytes (all 887), WrapperSounds 12 (89,084 of 89,092), SimpleSounds 11/15/19 (0, 1 or 2 children). Most used: the tristate flags (29,355), volume (47,000), category hash (27,350), pitch (11,726), low-pass cutoff (4,560), pan (4,922).

Examples:

- The jazz track's StreamingSound: tristate flags `0xaaaaa8aaaaaaaaaa` (one flag cleared) and group 3 bit 1 = 0. The body is u32 205,194 ms, `0c`, count 1, child.
- The StreamingSound at `0xeb78`: volume +300 mB, low-pass 5,000 Hz, high-pass 1,000 Hz.

- **StreamingSound** (a track's `+0xc` target): a header, a u32 length in ms, a byte `0x0c`, a u8 child count, then that many u32 children. A child is an ordinary pool reference (see *Pool order*), usually with mask 2, so it resolves to an index key in the sounds chunk. All 3,048 parse this way.
- **SimpleSound**: `+0` class, `+1` header byte, `+2` u32 **container hash**, `+6` u32 **wave hash**, then (in the 21-byte radio form) 2 bytes, a count and two pool references to its channel sounds. List B marks `+2`, so B lists the container references, like GTA V's pack table.
- **Channel sound** (class `0x11`, 887 objects): plays one channel of its parent's wave. After the header (see *Sound header*) the body is a u8 **channel index**, then 12 bytes that are zero in 868 of the 887. Under a SimpleSound, the *i*-th channel object has channel *i* in 2,805 of 2,821 pairs. The header places the channel:
  - M = `0x0011`, group 4 mask `0x40` → the **speaker mask**: `0x01` = front left, `0x02` = front right (`0x41`/`0x82` in 10 sounds);
  - M = `0x0005`, group 2 mask `0x01` → the **pan angle** in degrees: 315/45, 270/90 or 307/53;
  - no header → only the channel.

  The exe keeps the stereo pan pairs right after the channel sound's vtable (`t+0x65f7e20` + `0xf0`): {315, 45}, {270, 90}, {135, 225}. At run time the channel sound holds the pcm source at `+0x21c` and the channel at `+0x21e`, which is why both channels of a station's track name the same stereo decoder.

  **Radio:** 2,502 of the 3,048 StreamingSounds play through the same two channel objects: `b301223e` (`00 40 01`, channel 0, front left) and `20e07dff` (`00 40 02`, channel 1, front right), stored once at `0x2a520e`/`0x2a5220`. A new stereo track can point its SimpleSound at those two and write no channel objects of its own. On menu station `f3992334`, the music and two clip lists use the 21-byte SimpleSound with this pair. The 11 clips use a 16-byte SimpleSound with no channel objects and are **mono**. Their header sets the speaker mask to `0x03` (front left + front right), so one channel plays on both speakers. Checked on the bank `Core.RadioStation.african` (found as the bank whose container hash matches `joaat("core.radiostation.african/accuse")`): each clip's wave hash & `0x1fffffff` names a stream there with the StreamingSound's length (e.g. `19bcf9ec`, 49.42 s = 49,421 ms). Exported to WAV, all 11 clips have 1 channel, while the songs `ACCUSE` and `ASSANSSAN` have 2. openrage's "1 channels" line counts AWC streams, not Opus channels: songs show it too.
  - Other parents use channel objects too, such as class `0x31` (four, all channel 0) and `0x1e`/`0x2c` (one).
- **Names:**
  - wave hash = `joaat(track)`, for example `joaat("modaji")`;
  - container hash = `joaat("<bank>/<track>")`, for example `joaat("core.radiostation.leonida_jazz_radio/modaji")` = `0xce442074`, one container per track;
  - the container is the file `<track>.awc` inside `audio.rpf/sfx/<Bank>.rpf`;
  - the stream id inside it is `joaat(track) & 0x1fffffff`.
- **Checked:** all 25 tracks of hidden station `5a9bf03c` were found in `Core.RadioStation.leonida_jazz_radio`, each with a stream length equal to the StreamingSound's milliseconds (`AGUIA_NAO_COME_MOSCA` 205.19 s = 205,194 ms). openrage names the bank's entries `modaji.awc`, `rotation.awc` and so on when given the track names.

Full chain for one song:

```
station 5a9bf03c -> track list 732b76e6 -> track array -> track ec6970ff
  -> StreamingSound (205,194 ms) -> SimpleSound {container joaat("core.radiostation.leonida_jazz_radio/aguia_nao_come_mosca"),
                                                  wave joaat("aguia_nao_come_mosca")}
  -> audio.rpf/sfx/Core.RadioStation.leonida_jazz_radio.rpf/aguia_nao_come_mosca.awc, stream 0x01dcf97c
```

**Where the station objects come from.** The owner's station objects are built from class-`0x0e` **station lists** named `RADIO_STATIONS_%02u` (the format string is at `0x14677972c`), looked up by `joaat` of the name:

- `t+0x1dff060`, the owner's setup, looks up `RADIO_STATIONS_01` (`14da885c`) and passes it to `t+0x1984310`. Then it loops `RADIO_STATIONS_02` to `_16` and passes each one it finds to `t+0x242ea80`.
- A station list is a u8 count at `+5`, then that many u32 references from `+8`, each to a station record (class `0x10`).
- `t+0x1984310` (list 01) creates a station object for every record: it allocates 0x660 bytes, runs the constructor `t+0x1984410(object, record)`, and appends the object to owner `+0x40`, bumping `+0x840`.
- `t+0x242ea80` (lists 02–16) does the same for a record whose id has no station yet. If a station with that id already exists (`t+0x9c9040`), it **merges** instead: each of the record's track lists (`+0x3c`/`+0x40`) is added to the existing station's category blocks through `t+0x14d88e0`. Four flags for that call come from bits of the list entry's byte at `+8` (see "The merge flags" below).
- Neither path checks owner `+0x40`'s room: 256 slots (`+0x40`–`+0x83f`), 141 used.

In the data, `RADIO_STATIONS_01` holds all 141 station records. Lists 02–16 aren't in `core.metadata.rpf`, and not in `story000.metadata.rpf` either (`pack/story000/story000.rpf/audio/`, loaded by changeset `ccs_story000_audio_metadata.meta` as an `AUDIO_RPF_FILE` with `CONTENTS_AUDIO_METADATA`, flags `Persistent`; its game-objects chunk has no classes `0x0e`, `0x10`, `0x11` or `0x0f`). So the 15 slots appear to be left for content packs.

**The merge flags.** The four flags are per-station switches for DJ talk over a track's **intro** and **outro**. They're the same four that base stations get from their own record (the station init `t+0x242ecb0` uses the same masks at `0x14615bbe0`), so a merged list and a base list behave alike. The path, all in the code:

1. In the station's list entry (12 bytes, `{ref, -1, u32}`), the byte at `+8` holds the flags. The masks `{01, 02, 04, 08}` (`vmovmskps`) turn bit `0x08` into `a3`, `0x04` into `a4`, `0x02` into `a5` and `0x01` into `a6`.
2. `t+0x14d8ab0` stores them in the category block's 16-byte entry at `+8`, `+9`, `+0xa` and `+0xb`.
3. The gatherer `t+0x1d29560` copies each track into a 24-byte record `{track, category, …, +0x10..+0x13}`. Each of the four bools there is the entry flag **or** a two-bit field of the track list's flags (class `0x11` `+1`) equal to `01`: bits 4–5, 6–7, 8–9 and 10–11 (`t+0x2427500`, `…520`, `…550`, `…580`).
4. The station's queue step `t+0x245ddb0` (called from the station update `t+0x2199c0`) picks a record (`t+0x245e880`) and copies it into the new music item through `t+0x245e7b0`: track and category to item `+0x18`/`+0x10`, the four bools to item `+0x46..+0x49`. Item `+0x44`/`+0x45` are set to 1 when the category's flag bit 0 (`+0x18`) is set.
5. The track object's init (vtable `0x1461da120`, slot `0xb0` = `t+0x11b0bd0`) copies item `+0x44..+0x49` to its own `+0x3a3..+0x3a8`. The same function reads the wave's markers (class `0x13`) by hash: `intro_start` (`449687ba`) and `intro_end` (`2cc6e05e`) into `+0x374`/`+0x378`, and `outro_start` (`7dce9fa0`) and `outro_end` (`71d8dcad`) into `+0x37c`/`+0x380`, in ms. A missing intro start becomes 0, and a missing outro end becomes the track's length. (The names match the hashes under `joaat`.)
6. When a DJ item is queued (`t+0x245e150` → `t+0x1168860`), an intro item (item `+0x122`) asks the next track for its intro window (`t+0x1168c80`) and then clears that track's `+0x3a3`. An outro item (`+0x123`) asks the current track for its outro window (`t+0x1168be0`) and clears `+0x3a4`.
7. In each window function, if the "forced" byte is 1, the DJ item gets `+0x124 = 1` and `+0x125 = 1` and the call returns true without looking at markers. Otherwise `t+0x245e6e0` turns the two markers into the item's window (`+0x48`/`+0x50`, seconds), but only if the window starts at least 251 ms after the current position. The item's `+0x125` is then set from the "overrun" byte.
8. The line chooser `t+0x2459e10` skips a DJ line that is longer than the window (`+0x50 − +0x48`), unless item `+0x125` is 1. It also skips lines shorter than item `+0x58`. The speech object's init `t+0x11b1900` keeps `+0x124` (forced) and uses the next track's start time for a forced intro [inferred: a forced line is placed by track time, not by marker window].

| entry bit | block entry | list flag bits | track | meaning |
|---|---|---|---|---|
| `0x08` | `+8` | 4–5 | `+0x3a5` | intro forced: an intro line may play without intro markers, and isn't fit to a window |
| `0x04` | `+9` | 6–7 | `+0x3a6` | outro forced: the same for the outro |
| `0x02` | `+0xa` | 8–9 | `+0x3a7` | intro overrun: an intro line may run longer than the `intro_start`–`intro_end` window |
| `0x01` | `+0xb` | 10–11 | `+0x3a8` | outro overrun: the same for the outro window |

In the data, none of the 493 track lists sets any of the four pairs (all `00`), so only station entries use them. Of 473 station entries, 26 do, and all but three are in the music category `2be42a81`:

- 23 entries use `0x4` (outro forced). Station `c93a6878` alone has 17 of these; the others are `0d1d1def`, `1e46dd6f`, `5869fb39`, `f2082835` (two) and `bd4f1e73` (two lists, in categories `35224942` and `d4f555bd`).
- `bd3ee99f` and `ef31c3e4` use `0xc` (both forced).
- `52d5c2c4` uses `0x3` (both overruns).

So a song without `outro_*` markers still gets DJ outros on the stations that set `0x4`. For Slopcast songs, which won't have markers unless we write them into the wave, setting `0x0c` on the entry lets the DJ talk at both ends.

**When it runs.** `t+0x1dff060` is called from `t+0x5c0f040`, which the audio system's init function `t+0x24269b0` calls in its mode-`0x20` branch (the session init, see "Releases are not saved"). That block is guarded by a flag at `0x1475918a0`: set to 1 after the block (`t+0x2426bc6`), and cleared only in `t+0x2425c90` (`t+0x2425f97`), which the same function calls in its mode-2 branch. So the stations are built **once**, at the first session init after the audio core starts, not again on later sessions. A pack's station list has to be loaded by then.

**What this means for new slots** [inferred from the code; not tested]: a content pack whose audio metadata holds a class-`0x0e` object named, for example, `RADIO_STATIONS_02`, listing new class-`0x10` records, would get real station objects. They'd go into the owner's list with their records, track lists and categories, like the base stations. The same list could also add track lists to a base station by listing a record with that station's id. Still to settle: whether the title (under VODKA) loads such a pack, whether the menu then shows the station (record flag byte; the name/logo entry comes from `radiostationmetadata.#mt` or radioslot's array). The merge flags are settled (see "The merge flags"): a pack's record sets them per list in its entry byte, as base stations do.

Still open:

- Track-category flags: bits 2 and 3 have no reader found, and the code that matches the bit-4/5 sound tags (chunk-17 class `0x12` sets) wasn't traced. The two tag hashes are unnamed.
- Selector conditions: the writer of the class-`0x23` counter (state `+0x60`), to confirm the plays-in-a-row reading; whether table curves clamp to [min, max] at run time; the writer of station `+0x370` (a category; none found, see "The category picker"), which events run shutdown mode 8, the session shutdown that undoes list releases (the skeleton's dispatcher wasn't found; a live test settles it), a live read of the news category block's `+0x20` byte (1 by every code path found), the 10 unnamed contexts in four DJ voices (probably songs without track info), the hour ranges (runtime tables), the code that sets station `+0x360` (the record: confirmed by the category picker), and the fields of class `0x16`, the transition settings. The `0x2d`/`0x2e` reading (newest queued item, item after the current one) comes from the order of the station's item list, and needs a live check.
- The meaning of the unnamed header fields (groups 5–11 and a few in 1–4), and a live check of the guessed names.

Tool: `apps/slopcast/tools/radio/audiometa.py <extracted core.metadata dir>` prints the chunks and every station record. Add `--json out.json` to write the records, or `--station <id> […]` for a station's track lists and tracks with names and lengths, or `--sound <key> […]` to print a sound and its children as a tree, with each header field decoded, or `--schedule <id> […]` for a station's category rotation: each selector with its conditions and curves decoded, including the station's DJ (`+0x1c`: artists, voice, and line counts per named context and per song) and its DJ intro and outro selectors (`+0x24`, `+0x28`) when it has them (18 stations do), with each DJ item labelled. `--selector <key> […]` prints any selector (class `0x1f`) the same way, for example the ones the class-`0x17` tables point to.

**How the child numbering was found.** Objects are stored depth first, each followed by its children. So counting objects in file order matched about 90% of children, and failed wherever a child is shared: a shared child sits where it was first written, not after every parent. For example, WrapperSound `eaa1` has children `0x5f0` and `0x5f1`, and `0x5f1` is a class-`0x39` object at `0xf366`, much further on. The earlier parse had misread lists B and C as the pool. Read correctly, the 198,193-entry pool resolves every field.

## New station slots: where things stand (2026-12-20)

This section sums up the research for **new station slots**: stations the game builds itself, with every feature a base station has. It gives the findings, what is still open, and the order to pick it up in. The details are in [Station data on disk](#station-data-on-disk-2026-12-19). Everything here is static analysis of the exe and the shipped metadata. Nothing has been tried in the game, and no game file was changed: `openrage` was used only with its read-only commands.

### What is settled

**How the game builds a station [code].**

1. At the first session init after the audio core starts (init mode `0x20`, guarded by `0x1475918a0`), `t+0x1dff060` builds the station objects. It runs **once per process**.
2. It reads class-`0x0e` station lists named `RADIO_STATIONS_%02u` (by `joaat`). `_01` makes a 0x660-byte station object for each class-`0x10` record it lists.
3. `_02` to `_16` do the same for new ids, and **merge** into existing stations for ids that already exist (`t+0x242ea80` → `t+0x14d88e0`).
4. The owner has 256 slots, 141 of them used, with no bound check.
5. `_01` holds all 141 base records. `_02`–`_16` exist in neither `core.metadata.rpf` nor `story000.metadata.rpf`, so they appear to be left for content packs.

**What a station is made of [code, data].**

- **Record** (class `0x10`): flags (`0x04` locked, `0x10` hidden), id, DJ at `+0x1c`, DJ intro and outro selectors at `+0x24`/`+0x28`, transitions at `+0x18`, and track-list entries at `+0x3c`/`+0x40` (12 bytes each). Each entry's byte at `+8` holds the four merge flags.
- **Track list** (class `0x11`): category at `+8`, track array at `+0x44`, or `+0x44` = -1 and the tracks inline (u16 count `+0x48`, refs from `+0x4c`). Its flags word holds the state (`01` = held back, released by native `0x244be52884a66c63` and undone at manager reset, never saved) and two-bit fields 4–11 (DJ intro/outro switches).
- **Track** (class `0x0f`): sound ref at `+0xc` (the `joaat` of `<station path>/<track-info name>`) and track info at `+0x10` (the name used for DJ song intros and outros).
- **Category** (class `0x1c`) has these flag bits:
  - bit 0: music;
  - bit 1: shared state;
  - bits 4 and 5: sound tags `34ae6fc1` and `5e37182e`;
  - bits 2 and 3: no reader found.
  - Its parent is at `+0x10`, its state group at `+0x1c`.
- **Scheduler:** selectors (class `0x1f`) with condition classes, all decoded. `audiometa.py --schedule` prints them.
- **DJ:** class `0x38` with a voice in the speech chunk; contexts are named with partial `joaat`. Lines are fitted to the song's `intro_start`/`intro_end` and `outro_start`/`outro_end` wave markers.
  - The merge flags `0x08`/`0x04` allow an intro or outro without markers.
  - `0x02`/`0x01` let a line run past the window.
- **News:** a table shared by all stations, filled from the news category's lists. The story bulletins list is empty in the shipped data.
- **Sounds:** StreamingSound (`0x08`) and its children lead to the wave bank in `audio.rpf/sfx/Core.RadioStation.<name>.rpf/*.awc`.
- **Save game:** saves per-station play state and news flags, but no list state.

**What this means for a Slopcast pack [inferred].** A pack whose audio metadata holds a `RADIO_STATIONS_02` list would get real stations, built like the base ones: its own class-`0x10` records, `0x11` lists, `0x0f` tracks, `0x1c` categories and sounds. Those stations would have the scheduler, DJ, news and transitions. The settings to start from:

- Merge flags `0x0c` on each list entry, so the DJ talks without markers.
- Category flags copied from the base category being imitated (13 for music).
- List state `00`, so lists aren't held back.

### The metadata loader (traced 2026-12-20)

Static analysis of `game_scarlett_master.exe`; nothing run. RVAs are `t+0x…` as above.

**File-type registration [code].** The enum tables hash names with case-sensitive `joaat`. `AUDIO_RPF_FILE` (`48079bc5`) = file type `0x233`; `CONTENTS_AUDIO_WAVEDATA` (`dbe7e22b`) = `0x10`; `CONTENTS_AUDIO_METADATA` (`c680a223`) = `0x11`. At `t+0x1d53296` the title registers the mount handler at `t+0x75a0788` (vtable `t+0x61ddcd0`) for type `0x233`, through `t+0x1b37510(type, handler, 1)`. Vtable slot 1, `t+0x10f2c50`, is the load. It does nothing unless byte `t+0xaa31c52` is 1, then switches on the data file's contents (`+0xac`): `0x10` → `t+0x54f5e60` (wave data), `0x11` → `t+0x10f2eb0` (metadata). Slot 2, `t+0x23fdd70`, is the unload.

**What `t+0x10f2eb0` does with a metadata file [code]:**

1. Skips the file if its name hash is already in the handler's set (`+0x28`/`+0x30`).
2. Takes the file name up to the `:` as the device (`t+0x5ca9700`), and mounts the RPF at `audio:/<device>/` (`t+0x10f2d90`; wave data goes to `audio:/sfx/<device>/`). The `audio:/` strings are 8-byte obfuscated strings, decoded in place.
3. Reads `audio:/<device>/config/chunklist.txt`. Each line is `<chunk name>:<file>:<type>`, for example `Story000Common:dlcStory000_game_common:GameObjects`. In the extracted RPFs it's the `…c191c675a751932d.txt` entry. The parser `t+0x1ceaca0` maps the type (lowercase `joaat`) to a manager index: **GameObjects 0**, Sounds 1, Music 2, Speech 3, ModularSynth 4, AudioConfig 5, DynamicMixer 6, Curves 8. Lines of any other type, `Categories` included, are skipped.
4. For each line: `mgr = t+0x4ddb100(index)` (the table at `t+0x764e3a0`), then path = `audio:/<device>/config/<file>.dat`.
   - If the chunk is in the handler's pending list (a chunk unloaded earlier), it's switched back on by name (`t+0x25abc60`).
   - Otherwise **`t+0x1bd3030(mgr, chunkName, path, 0, 0)`** loads it. That calls `t+0x259fbc0(mgr, name, path)`, which tries `<path><mgr+0xc4 version>.rel` and then `<path>.rel` (so a file is `<file>.dat<ver>.rel`, as in GTA V). It opens the file as an `fiStream` (`t+0x48c90`), reads the 4-byte version, adds a 0xF8-byte chunk record to `mgr+0x58` (count `u16 mgr+0x60`), parses the stream (`t+0x1f8b9b0`, `t+0x1b4b380`) and sets the record's enabled byte `+0xf1`. Byte `+0xf2` is set when the path contains `common`.
5. After the loop, for each chunk that loaded: `t+0x1947630(mgr, name)` fixes up the chunk record, and `t+0x19804c0(index, name)` → `t+0x19804f0(index, chunk, 1)` tells the other managers.

The `.rel` stream is the chunk format `metawriter.py` writes: `roundtrip` output is byte-identical to the extracted chunk files.

**Two ways in [inferred from the above]:**

- **Files.** Our own `slopcast.metadata.rpf`, holding `config/chunklist.txt` and `config/<file>.dat<ver>.rel`, listed as `AUDIO_RPF_FILE`/`CONTENTS_AUDIO_METADATA` in a changeset. But the game finds packs through `common:/data/levels/%s/dlclist.xml` (in `common.rpf`) and each pack's `setup2.xml`. A new pack, or a changeset added to `story000`, means **changing game archives**. That breaks the rule that game files stay read-only, unless VODKA can overlay files (not checked).
- **In memory (preferred).** RAGE's memory device is in the title (`memory:$%p,%d,%d:%s`, made by `t+0x14e7eb0(buf, bufSize, ptr, size, freeOnClose, name)`). The DLL can run the loop body itself, with no file added and no game file changed:
  1. `mgr = t+0x4ddb100(2)` (Music; corrected 2026-12-27, these notes said 0, GameObjects). The stations' chunk is `config/music_common.dat86.rel`, and the station build itself asks for manager 2.
  2. Path = `memory:$<ptr>,<size>,0:slopcast_music_common.dat`. The `.rel` suffix that `t+0x259fbc0` appends ends up in the name, which is only a label. Keep `common` in it so `+0xf2` matches the base chunks.
  3. `t+0x1bd3030(mgr, "SlopcastCommon", path, 0, 0)`, then `t+0x1947630(mgr, "SlopcastCommon")` and `t+0x19804c0(2, "SlopcastCommon")`.
  4. Do it **before the station build**: for example, detour `t+0x1dff060` and load the chunk at its entry, before calling the original. By then core and story000 are loaded, so our references into them resolve. The buffer must stay alive, since the chunk may keep pointers into the stream's data: allocate it with the title's allocator (see RADIO.md) and never free it.

The memory device passes the loader's checks [code, 2026-12-27]: its "exists" (vtable `0x1462fdd70`, `+0x168`) always answers `0x80`, and its "open" (`+0x20`) takes a read-only `memory:` path. Not yet confirmed: who sets byte `t+0xaa31c52` (no writer found with the usual patterns; it reads as "audio on").

### What is still open

**Gates (must be answered before building packs):**

1. **Does the title load our audio metadata under VODKA?** It must be loaded by the first session init. The loader is traced (see [The metadata loader](#the-metadata-loader-traced-2026-12-20)). The preferred route is the DLL loading the chunk from memory at the entry of `t+0x1dff060`, which adds no file. It still needs a live test, so **ask the user before testing**.
2. **Does the menu show a new station?** That depends on the record flag byte and on name and logo. Name and logo come from `radiostationmetadata.#mt` or radioslot's array; hooks A–C cover the text side (see [Proposal](#proposal-our-own-name-title-and-artist)).
3. **Does our audio play through the game's own path?** A pack needs sound objects and a wave bank (`.awc`, Opus) that the streaming code accepts. The other route is the existing live push ([In-engine audio path](#in-engine-audio-path)) under a game-built station.

**Tooling:**

- **Done (2026-12-20): `metawriter.py`**, the writer for the audio metadata chunk format. It models a chunk as objects (key, raw bytes, references as target hash + manager mask) and rebuilds the index, A/B/C lists, pool and reference positions. `roundtrip <dir>` writes every standard-trailer chunk of core and story000 back byte for byte. `testpack <core dir> <out.bin>` builds the step-2 test chunk and checks it (below).
- **Done: the test chunk (step 2, offline).** `testpack` writes a music chunk (type `0x56`, 1,824 bytes, 8 objects, 70 pool entries) holding:
  - `RADIO_STATIONS_16` (`93108612`; `--slot` picks another), listing one record;
  - a copy of the menu station `f3992334`'s record, with id and key `joaat("SLOPCAST_TEST_01")` = `c02e66da`;
  - copies of its six track lists under new keys.

  Everything else (categories, track arrays, tracks, DJ, transitions, the chunk-17 object) is referenced by hash in the base chunk, as story000 does. The check walks it the way `t+0x1dff060` and `t+0x12df1a0` do: one station, flags `0x00` (visible), 6 lists, 124 tracks, no unresolved reference. Options: `--copy <id>`, `--name`, `--slot`, `--entry-flags` (e.g. `0x0c`). The copied lists keep their state words, so one of them (DJ speech, `2bcbae7c`) starts held back (`01`), as in the base station.
- **Done (2026-12-20): the loader is traced** (see [The metadata loader](#the-metadata-loader-traced-2026-12-20)). The container is now a choice between files (an RPF and changeset, which means changing game archives) and memory.
- **Done (2026-12-20), works in the game (live test A of 2026-12-27, CUSTOM-SLOTS.md): the in-memory load in the DLL**, `apps/slopcast/src/radiometa.rs`, behind `SLOPCAST_META=<chunk file>`. It reads the `testpack` chunk and detours `t+0x1dff060`. At the build's entry it copies the chunk into the title's memory, names it with the title's `t+0x14e7eb0`, calls `t+0x1bd3030`, `t+0x1947630` and `t+0x19804c0`, and logs the result and the music chunk count before and after. After the build it logs the owner's station count (`+0x840`) and the ids of the stations past 141. If the build's done byte is already set when the mod starts, it does nothing and says so. Its seven addresses are in modsig's new non-core `slots` group; all resolve in build 1794606036 (`tests/exe.rs`).
- A way to **build or repack an `.awc`** with our songs and their markers, unless gate 3 goes the live-push way.

**Research still open** (none blocks a first test):

- Category flag bits 2 and 3 (no reader found). The code that matches the bit-4/5 sound tags (chunk-17 class `0x12` tag sets) wasn't traced, and the two tag hashes have no names.
- The writer of the class-`0x23` counter (state `+0x60`), and whether table curves clamp at run time.
- The writer of station `+0x370`. None was found; if it's never set, weather object `a9fb82f0` is dead.
- Which events run shutdown mode 8 (the session shutdown that undoes list releases). The dispatcher wasn't found.
- A live read of the news category block's `+0x20` byte (1 on every code path found).
- The 10 unnamed DJ contexts in four voices (probably songs without track info).
- The hour ranges (runtime tables), and the fields of class `0x16` (transition settings).
- The reading of `0x2d`/`0x2e` as "newest queued item" and "item after the current one" (needs a live check).
- The unnamed sound header fields (groups 5–11 and a few in 1–4).
- For a forced DJ intro, whether the line is placed by the next song's start time (inferred from `t+0x11b1900`).

### Suggested order

Since 2026-12-27 the plan is [CUSTOM-SLOTS.md](CUSTOM-SLOTS.md); this list is how it stood on 2026-12-20.

1. ~~Write a minimal metadata writer that round-trips.~~ Done: `metawriter.py roundtrip`, byte-identical.
2. ~~Build a test pack chunk.~~ Done: `metawriter.py testpack`. ~~Trace the metadata loader.~~ Done (2026-12-20): load it from memory through the title's `memory:` device. ~~Write that load into the DLL.~~ Done: `radiometa.rs`, `SLOPCAST_META`.
3. After the user's go-ahead, load it in the game (gates 1 and 2).
4. Then decide on audio (gate 3): new sounds and `.awc` banks, or live push.
5. Then DJ markers, categories and the scheduler for our own content.

### Working state

- In the repository since 2026-12-27: these notes, `audiometa.py`, `metawriter.py`, `radiometa.rs` with its wiring in `lib.rs` and `front.rs`, and modsig's `slots` group.
- Extracted metadata, disassembly dumps and helper scripts are not in the repository; re-extract with `openrage extract` (read-only; the command is in CUSTOM-SLOTS.md).
- Rules kept so far:
  - game files are only read, with openrage's read-only commands (`info`, `ls`, `audio`, `xml`, `extract`, `find`), never `keys` or writes, and no online name list;
  - no Spotify or streaming integrations; stations are local packs.

## What still needs a live check

1. **With hooks A and B in:** open the menu on our station and check that the name, title and artist show, and that the title changes when our song changes.
2. **Whether non-selected stations show a song in the menu.** If they do, find the reader of the station object's `+0x20` track (see Proposal, "What is not needed").
3. **Name from id or word 1** (only matters for The Vault): unlock it and see whether the menu says "The Vault" or "The Vault Radio".
4. **Record layout:** compare the raw record words across the 141 objects, to place the track-list refs.

## Appendix: disassembly excerpts

```
; native 0x2698153dbc2b0b9a (title label)
t+4bf3a2e  mov rax,[rsi]                 ; args (16-byte handle)
t+4bf3a3e  call t+0x4c0bbd0
t+4bf3a47  cdqe
t+4bf3a49  mov [rcx],rax                 ; result 0 = sign-extended label hash
; t+0x4c0bbd0: handle -> entity (t+0x350170) -> radio object; [x+1c0]; -> t+0x4c0bc70(out, track)
t+4c0bcaa  call t+0x2462c30              ; text id at the play position
t+4c0bcb4  lea rdx,"%dS"
t+4c0bcc1  call t+0x53c8340              ; format
t+4c0bce1  call t+0x4fc2180              ; atStringHash (namespace 0)
; t+0x2462c30
t+2462c3b  call qword ptr [rax+88h]      ; play position (s)
t+2462c41  vmulsd xmm0,xmm0,[1000.0]
t+2462c49  mov ecx,[rsi+0BCh]            ; timeline count
t+2462c4f  mov rdx,[rsi+0C0h]            ; timeline {start_ms, text_id}
t+2462c60  jmp t+0xfbbea0                ; last entry with start <= ms

; native 0xfb9357464d7135ea (station at index) -> t+0x4c07dd0
t+4c07ddf  call t+0x5335960              ; [owner+0x40+i*8] or 0
t+4c07de9  mov rax,[rax+360h]            ; record
t+4c07df5  mov eax,[rax+8]               ; id
t+4c07dfa  lea rdx,"OFF" ; xor ecx,ecx ; call t+0x4fc2180   ; past the end: label of "OFF"

; t+0x15047c0 (label string -> text), the proposed hook
t+15047c0  push rsi ; push rbx ; sub rsp,28h
t+15047cb  call t+0xc3f380               ; resolve if needed
t+15047d0  test byte ptr [rsi+2Fh],4
t+15047f6  mov rax,[rsi+10h]             ; the text

; t+0x4ffe10 (text file lookup)
t+4ffe49  and r8b,7Fh                    ; h2 = hash & 0x7f
t+4ffe4d  shr ecx,7 ; and ecx,edx        ; group = (hash >> 7) & mask
t+4ffe5c  imul r8,rcx,110h               ; 0x110-byte groups
t+4ffe69  vpcmpeqb xmm2,xmm1,xmm0        ; match control bytes
t+4ffe9d  cmp [r8+r11],esi               ; slot key == hash
t+4ffecc  mov rax,[r9+rax+18h]           ; value

; track-list held-back check t+0x2461d10
t+2461d3b  call t+0x5171e80              ; metadata object by hash (chunk 2)
t+2461d64  mov r8d,11h ; call t+0x4dd33e0 ; class 0x11 = track list
t+2461d90  call t+0x51c3bb0              ; station 0x48548c26?
t+2461d99  mov eax,[rdi+1] ; and eax,3 ; cmp eax,1   ; ... then its own bit
t+2461dd8  mov rcx,[rsi+3B8h] ; mov edx,[rsi+3C0h] ; call t+0x1cba40   ; else the station's map
```
