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
12. [What still needs a live check](#what-still-needs-a-live-check)
13. [Appendix: disassembly excerpts](#appendix-disassembly-excerpts)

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
| **Track-list unlocks** | Per station: a hash map at **station object `+0x3b8` (buckets) / `+0x3c0` (count)**, nodes `{u32 list hash, u64 value, u64 next}`; the value holds `{+4 n, +8 entries (16 bytes, u64 key first), +0x10 bitset, +0x20 enabled}`. Also a global map at **owner `+0x860` / `+0x868`** checked first. Station **`0x48548c26`** is special (`t+0x51c3bb0`): its lists keep the unlock in bit 0 of the list's own flags. [code] | Native `0xf1fd815062f68265(station, list)` = is it unlocked (`t+0x4bf66f0` → `t+0x4c06480` → `t+0x2461d10`); `0x22d9b7eec3d13712(station, list)` = unlock (sets bit 0, `t+0x24618b0`). The menu script asks this for `0x48548c26` with 11 list hashes on every menu step [log]. | Not needed: our playlist is ours. A pack could have "locked" tracks the mod controls itself. |
| **Random station** | Station id **`0xEBE23568`** picks a random visible one (`t+0x9c9040`) [code] | Station lookup by id | n/a |
| **Per-record values** | Record `+0x10` float, copied to the emitter (`[rdx+0x11c]`, `t+0x245e279`; owner `+0x979` and object `+0x655` switch it) [code], probably a volume like GTA V's AmbientRadioVol [inferred]. Record `+0x20` u32 is looked up as a metadata object of type `0x37` or `3` (`t+0x245dfbc`) [code]: a sound or DJ reference? [inferred]. Record `+0x38` is used when non-zero as a class `0x0c` lookup (`t+0x24616f6`) [code]. | Title radio code | Take them over as they are (we take over a hidden object's record). Our player ignores them. |
| **Flag bits `0x01` / `0x02`** | Record `+1`. For track lists, bit 0 = unlocked (above). For station records the meaning is unknown. The flag word looks like RAGE metadata tristates (`0xaaaa…` high pairs = "unset") [inferred]. | | Unknown, harmless so far |
| **DJ talk, idents, adverts, news** | Not located. In RAGE they are track lists of other categories under the same station [inferred]. The track's second marker list (`+0xc8..+0xd0`) is probably DJ/beat timing [inferred]. | | Our pack format has `kind` = `ident`/`advert`/`dj`; interleaving is the mod's own job. The game's DJ for the hidden object plays muted. |
| **Menu order** | The name/logo array order (RADIO.md) | | **Has it** (appended) |
| **Station changed event, current station** | Natives `0x334fa1e99a0a0520`, `0x383462bd52ad0e50` [log] | | Used by radioplay |
| **Per-vehicle or per-area preferred stations** | Not located. Candidates are the vehicle natives in `t+0x4a8xxxx` that take a vehicle handle (for example `0xf5794c05d9290abc` → `t+0x4aab310`), not mapped. | | Open |
| **Save/load of unlocks** | Not located [inferred: saved with the story] | | n/a |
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

; track-list unlock check t+0x2461d10
t+2461d3b  call t+0x5171e80              ; metadata object by hash (chunk 2)
t+2461d64  mov r8d,11h ; call t+0x4dd33e0 ; class 0x11 = track list
t+2461d90  call t+0x51c3bb0              ; station 0x48548c26?
t+2461d99  mov eax,[rdi+1] ; and eax,3 ; cmp eax,1   ; ... then its own bit
t+2461dd8  mov rcx,[rsi+3B8h] ; mov edx,[rsi+3C0h] ; call t+0x1cba40   ; else the station's map
```
