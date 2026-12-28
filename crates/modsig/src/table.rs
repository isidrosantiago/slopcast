//! Every address the radio mod uses, with the way to find it in any build
//! and its RVA in build 1794606036 as its key.
//!
//! Natives: their ids from a scan of build 1794606036's native table. Other
//! entries: signatures written by `examples/sigmake.rs` on build 1794606036
//! and checked by the tests in `tests/exe.rs` (each matches exactly once and
//! gives the old RVA).

use crate::resolve::{Entry, How, Kind, Pick, Scope, Sig};

const fn native(name: &'static str, legacy: u32, group: &'static str, id: u64) -> Entry {
    Entry { name, legacy, group, kind: Kind::Native, how: How::Native(id) }
}

const fn func(name: &'static str, legacy: u32, group: &'static str, sigs: &'static [Sig]) -> Entry {
    Entry { name, legacy, group, kind: Kind::Function, how: How::Sigs(sigs) }
}

const fn global(name: &'static str, legacy: u32, group: &'static str, sigs: &'static [Sig]) -> Entry {
    Entry { name, legacy, group, kind: Kind::Global, how: How::Sigs(sigs) }
}

const fn vtable(name: &'static str, legacy: u32, group: &'static str, sigs: &'static [Sig]) -> Entry {
    Entry { name, legacy, group, kind: Kind::Vtable, how: How::Sigs(sigs) }
}

pub static ENTRIES: &[Entry] = &[
    // The mod's place on a script thread (apps\slopcast hook.rs) and the
    // world watch (world.rs): when the player is placed and the clock runs.
    native("GET_ENTITY_COORDS", 0x3c09d00, "base", 0x6c660bb25792a0f9),
    native("VI_GET_CLOCK_EPOCH_SECONDS", 0x3cd3220, "base", 0xed1bc94d87027417),
    native("PLAYER_PED_ID", 0x4504480, "base", 0x6471f11ff69d8a77),
    // The log's fps (perf.rs); the mod runs without it.
    native("GET_FRAME_COUNT", 0x3e85700, "perf", 0x030eff3e882056a7),
    // The lock every native handler takes, read from two handlers' common
    // shape: `lea rdi, [lock]; mov rcx, rdi; call LOCK` ... `jmp UNLOCK`.
    global("COMMAND_LOCK", 0xaad44e0, "probe", &[
        Sig { scope: Scope::Native(0x5c09919cec2dcb5d), pattern: "48 89 CE 78 ?? 48 8D 3D ?? ?? ?? ?? 48 89 F9 E8 ?? ?? ?? ??", pick: Pick::Rel { disp: 8, end: 12 } },
        Sig { scope: Scope::Native(0x09692ffdaab262ac), pattern: "48 89 CE 78 ?? 48 8D 3D ?? ?? ?? ?? 48 89 F9 E8 ?? ?? ?? ??", pick: Pick::Rel { disp: 8, end: 12 } },
    ]),
    func("LOCK", 0x4b40, "probe", &[
        Sig { scope: Scope::Native(0x5c09919cec2dcb5d), pattern: "48 89 CE 78 ?? 48 8D 3D ?? ?? ?? ?? 48 89 F9 E8 ?? ?? ?? ??", pick: Pick::Rel { disp: 16, end: 20 } },
        Sig { scope: Scope::Native(0x09692ffdaab262ac), pattern: "48 89 CE 78 ?? 48 8D 3D ?? ?? ?? ?? 48 89 F9 E8 ?? ?? ?? ??", pick: Pick::Rel { disp: 16, end: 20 } },
    ]),
    // (LOCK and COMMAND_LOCK serve only the research probe, radioprobe.rs.)
    // The radio stations (apps\slopcast radio*.rs, RADIO.md): the current
    // station's native, the radio owner, the title's allocator, and the
    // logo's texture functions.
    // Signatures from VODKA's cached image of build 1794606036.
    native("RADIO_CURRENT_STATION", 0x4bf40d0, "radio", 0x383462bd52ad0e50),
    global("RADIO_OWNER", 0xab5cdf8, "radio", &[
        Sig { scope: Scope::Code, pattern: "4C 8B 35 ?? ?? ?? ?? 48 89 FA 4C 89 F1 E8 ?? ?? ?? ?? 4C 89 F1", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "48 8B 05 ?? ?? ?? ?? 80 B8 FC 0F 00 00 01 74 ?? 80 BF 50 06 00 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    func("TITLE_ALLOC", 0x4d9c140, "radio", &[
        Sig { scope: Scope::Code, pattern: "BA 00 04 00 00 E8 ?? ?? ?? ?? 45 8B 46 04 4C 89 F1", pick: Pick::Rel { disp: 6, end: 10 } },
        Sig { scope: Scope::Code, pattern: "BA 00 02 00 00 E8 ?? ?? ?? ?? 45 8B 46 2C 4C 89 F1", pick: Pick::Rel { disp: 6, end: 10 } },
    ]),
    func("IMAGE_FROM_KEY", 0x4037a10, "radio", &[
        Sig { scope: Scope::Code, pattern: "41 56 56 57 53 48 83 EC 58 48 89 CF 4C 89 C1 4D 89 CE 4C 89 C6 48 89 D3 E8 ?? ?? ?? ?? 48 85 C0", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "C4 C1 78 10 06 C4 C1 78 29 01 E8 ?? ?? ?? ?? 48 8B 4F 10", pick: Pick::Rel { disp: 11, end: 15 } },
    ]),
    func("IMAGE_MAKE", 0x4036f20, "radio", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 54 56 57 55 53 48 83 EC 60 C5 F8 29 74 24 ?? 48 85 C9", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "48 89 44 24 ?? E8 ?? ?? ?? ?? EB ?? 31 C0 C5 F8 28 74 24 ??", pick: Pick::Rel { disp: 6, end: 10 } },
    ]),
    func("TEX_FIND", 0x4f66960, "radio", &[
        Sig { scope: Scope::Code, pattern: "56 48 83 EC 20 65 48 8B 04 25 58 00 00 00 48 89 CE 48 8B 00", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "48 8B 09 E8 ?? ?? ?? ?? 48 85 C0 74 ?? 48 89 C1 BA 00 04 00 00", pick: Pick::Rel { disp: 4, end: 8 } },
    ]),
    global("TEX_SLOTS", 0x9c3e108, "radio", &[
        Sig { scope: Scope::Code, pattern: "0F B7 43 06 48 85 C0 74 ?? 48 8B 0D ?? ?? ?? ?? EB ??", pick: Pick::Rel { disp: 12, end: 16 } },
        Sig { scope: Scope::Code, pattern: "4C 8B 3D ?? ?? ?? ?? 48 8D 0D ?? ?? ?? ?? 25 FF 0F 00 00 41 C1 E4 04", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    func("TEX_CREATE", 0x5204e60, "radio", &[
        Sig { scope: Scope::Code, pattern: "4C 89 F2 E8 ?? ?? ?? ?? EB ?? 41 83 E0 07 41 29 C0", pick: Pick::Rel { disp: 4, end: 8 } },
        Sig { scope: Scope::Code, pattern: "48 89 44 24 ?? E8 ?? ?? ?? ?? 4B 89 44 2F D4 48 85 C0", pick: Pick::Rel { disp: 6, end: 10 } },
    ]),
    func("TEX_LOCK", 0x5121690, "radio", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 55 41 54 56 57 55 53 48 81 EC F8 06 00 00 4C 8B 51 30", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "C6 41 3C 02 E8 ?? ?? ?? ?? 84 C0 0F 84 ?? ?? ?? ?? 48 8B 4F 20", pick: Pick::Rel { disp: 5, end: 9 } },
    ]),
    // The texture lookup's hashed index (tex_find's fast path): on/off
    // flag, u16 count per bucket, sorted entry array per bucket (4096,
    // by key & 0xfff). Our stations' made-up logo keys are added to it.
    // The station menu's text (RADIO-FEATURES.md): the car's current song
    // as title and artist labels, and the label string -> text function.
    native("RADIO_TRACK_TITLE", 0x4bf3a10, "radio", 0x2698153dbc2b0b9a),
    native("RADIO_TRACK_ARTIST", 0x4bf39b0, "radio", 0x4561e0ba4d1ce9ca),
    func("LABEL_TEXT", 0x15047c0, "radio", &[
        Sig { scope: Scope::Code, pattern: "56 53 48 83 EC 28 89 D3 48 89 CE E8 ?? ?? ?? ?? F6 46 2F 04", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "E8 ?? ?? ?? ?? 48 89 D9 89 EA 49 89 C0 E8 ?? ?? ?? ?? 41 89 C7", pick: Pick::Rel { disp: 1, end: 5 } },
    ]),
    // Text by hash (no label-string object): the "does this label exist"
    // check the menu makes before showing a song label goes through it.
    func("TEXT_BY_HASH", 0x375d280, "radio", &[
        Sig { scope: Scope::Code, pattern: "56 57 53 48 83 EC 40 45 31 C9 31 F6", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "E8 ?? ?? ?? ?? 48 89 C6 48 8D 05 ?? ?? ?? ?? 84 DB 4C 89 F1", pick: Pick::Rel { disp: 1, end: 5 } },
    ]),
    // The radio's in-engine audio (RADIO-FEATURES.md "In-engine audio
    // path"): the Opus decoder's output step (hook D), the decode table and
    // memory, the pcm source and sound pools, and the classes the station ->
    // track -> sound -> pcm source -> decoder chain is checked against.
    func("OPUS_OUTPUT", 0x4e64b10, "radio", &[
        Sig { scope: Scope::Code, pattern: "55 56 57 48 89 E5 48 89 CE 8B 89 58 5B 00 00", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "48 8B 83 A0 00 00 00 48 8D 0D ?? ?? ?? ?? 48 39 C8", pick: Pick::Rel { disp: 10, end: 14 } },
    ]),
    global("DECODE_TABLE", 0x9ae8960, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 8B 0D ?? ?? ?? ?? 89 42 04 48 B8 00 00 00 00 04 00 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "4C 8D 05 ?? ?? ?? ?? E8 ?? ?? ?? ?? 85 C0 0F 99 C0 48 83 C4 28", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    global("DECODE_MEMORY", 0x9ae98a8, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 8D 15 ?? ?? ?? ?? 4C 8D 05 ?? ?? ?? ?? E8 ?? ?? ?? ?? 85 C0 0F 99 C0", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "4C 8B 05 ?? ?? ?? ?? 45 69 C9 00 1E 00 00 89 C7", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    global("PCM_SOURCES", 0x9af29f8, "radio", &[
        Sig { scope: Scope::Code, pattern: "C7 05 ?? ?? ?? ?? E8 03 00 00 48 C7 05 ?? ?? ?? ?? 00 00 00 00 48 83 C4 28 C5 F8 77", pick: Pick::Rel { disp: 13, end: 21 } },
        Sig { scope: Scope::Code, pattern: "48 89 05 ?? ?? ?? ?? 89 35 ?? ?? ?? ?? 48 85 C0 74 ?? C4 E2 7D 20 05 ?? ?? ?? ??", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    global("PCM_SOURCE_COUNT", 0x9af2a00, "radio", &[
        Sig { scope: Scope::Code, pattern: "C1 E0 08 89 35 ?? ?? ?? ?? 8D 14 80 E8 ?? ?? ?? ?? 48 89 05 ?? ?? ?? ??", pick: Pick::Rel { disp: 5, end: 9 } },
        Sig { scope: Scope::Code, pattern: "89 35 ?? ?? ?? ?? 48 85 C0 74 ?? C4 E2 7D 20 05 ?? ?? ?? ?? C4 E2 7D 79 15 ?? ?? ?? ??", pick: Pick::Rel { disp: 2, end: 6 } },
    ]),
    global("PCM_SOURCE_STRIDE", 0x9af2a04, "radio", &[
        Sig { scope: Scope::Code, pattern: "B9 10 00 00 00 83 E0 F0 89 05 ?? ?? ?? ?? C1 E0 08", pick: Pick::Rel { disp: 10, end: 14 } },
        Sig { scope: Scope::Code, pattern: "89 C8 0F AF 05 ?? ?? ?? ?? 48 03 05 ?? ?? ?? ?? C3 CC CC CC", pick: Pick::Rel { disp: 5, end: 9 } },
    ]),
    global("SOUND_POOL", 0xab73aa0, "radio", &[
        Sig { scope: Scope::Code, pattern: "0F B6 56 7E 48 8B 0D ?? ?? ?? ?? 48 3D FF FF 00 00", pick: Pick::Rel { disp: 7, end: 11 } },
        Sig { scope: Scope::Code, pattern: "0F B6 46 7E 48 8B 0D ?? ?? ?? ?? 48 69 C0 D0 8A 00 00 48 8B 84 01 C0 8A 00 00", pick: Pick::Rel { disp: 7, end: 11 } },
    ]),
    global("SOUND_STRIDE", 0xab73a88, "radio", &[
        Sig { scope: Scope::Code, pattern: "44 8B 15 ?? ?? ?? ?? 31 D2 49 2B 41 06 49 F7 F2", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "0F AF 0D ?? ?? ?? ?? 4D 69 C0 D0 8A 00 00 4A 03 8C 00 B8 8A 00 00 EB ?? 31 C9 E8 ?? ?? ?? ?? 66 C7 46 72 FF FF", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    vtable("VT_RADIO_SOUND", 0x65f9580, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? 48 89 CE 48 89 01 83 B9 84 01 00 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? 48 8D 8E 28 01 00 00 48 89 06 E8 ?? ?? ?? ?? 48 8D 8E 2A 01 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    vtable("VT_STREAM_SOUND", 0x65f9010, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 83 EC 28 48 8D 05 ?? ?? ?? ?? 48 89 01 F6 81 F8 00 00 00 40", pick: Pick::Rel { disp: 7, end: 11 } },
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? C5 F8 57 C0 48 B9 00 00 00 00 00 00 F0 BF", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    vtable("VT_CHANNEL_SOUND", 0x65f7e20, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? 48 89 CE 48 89 01 0F BF 89 74 01 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? 48 8D 8E 08 01 00 00 48 89 06 E8 ?? ?? ?? ?? C4 E2 79 18 35 ?? ?? ?? ??", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    vtable("VT_WAVE_PLAYER", 0x65f4e20, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? C5 F8 57 C0 48 BA 00 00 80 3F 00 00 FF FF", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    vtable("VT_OPUS_DECODER", 0x65f4730, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 8D BE 00 01 00 00 48 8D 05 ?? ?? ?? ?? 48 89 F9", pick: Pick::Rel { disp: 10, end: 14 } },
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? 48 89 06 C7 86 34 01 00 00 00 00 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    vtable("VT_RADIO_TRACK", 0x61da120, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 83 EC 28 48 8D 05 ?? ?? ?? ?? 48 89 CE 48 89 01 E8 ?? ?? ?? ?? 48 89 F1 E8 ?? ?? ?? ?? 48 89 F1 E8 ?? ?? ?? ?? 48 89 F1", pick: Pick::Rel { disp: 7, end: 11 } },
        Sig { scope: Scope::Code, pattern: "48 8D 05 ?? ?? ?? ?? 48 8D 8E 10 01 00 00 C5 F8 57 C0 41 B8 08 01 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    // The stream tick's logo request by key (one request entry per key):
    // our logo keys are requested as the template's (RADIO-FEATURES.md
    // "Logos that vanish after a tab switch").
    func("LOGO_REQUEST", 0x3e42300, "radio", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 55 41 54 56 57 55 53 48 83 EC 58 C5 F9 7F 7C 24 ?? C5 F9 7F 74 24 ?? 89 D3", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "48 89 D1 44 89 CA 44 89 C3 E8 ?? ?? ?? ?? 48 85 C0", pick: Pick::Rel { disp: 10, end: 14 } },
    ]),
    global("TEX_INDEX_ON", 0x929df18, "radio", &[
        Sig { scope: Scope::Code, pattern: "B9 18 00 00 00 C6 05 ?? ?? ?? ?? 00 E8 ?? ?? ?? ?? 48 85 C0", pick: Pick::Rel { disp: 7, end: 12 } },
        Sig { scope: Scope::Code, pattern: "C6 05 ?? ?? ?? ?? 00 48 C1 E1 04 48 83 C7 10 48 89 7C 24 ??", pick: Pick::Rel { disp: 2, end: 7 } },
    ]),
    global("TEX_INDEX_COUNTS", 0x929df20, "radio", &[
        Sig { scope: Scope::Code, pattern: "4C 8D 0D ?? ?? ?? ?? 48 BA FF FF FF FF FF 01 00 00", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "49 BF FF FF FF FF FF 01 00 00 E8 ?? ?? ?? ?? 48 8D 0D ?? ?? ?? ??", pick: Pick::Rel { disp: 18, end: 22 } },
    ]),
    global("TEX_INDEX_BUCKETS", 0x929ff30, "radio", &[
        Sig { scope: Scope::Code, pattern: "48 8D 3D ?? ?? ?? ?? 48 C7 05 ?? ?? ?? ?? 00 00 00 00 48 8B 0C 3E", pick: Pick::Rel { disp: 3, end: 7 } },
        Sig { scope: Scope::Code, pattern: "48 8D 15 ?? ?? ?? ?? 41 81 E0 FF 0F 00 00 44 89 C0", pick: Pick::Rel { disp: 3, end: 7 } },
    ]),
    func("TEX_UNLOCK", 0x4e8abe0, "radio", &[
        Sig { scope: Scope::Code, pattern: "E8 ?? ?? ?? ?? 48 8B BC 24 ?? ?? ?? ?? E9 ?? ?? ?? ?? 8B 05 ?? ?? ?? ?? 48 39 44 24 ??", pick: Pick::Rel { disp: 1, end: 5 } },
        Sig { scope: Scope::Code, pattern: "48 89 D9 E8 ?? ?? ?? ?? 48 8B 57 08 0F B7 46 10", pick: Pick::Rel { disp: 4, end: 8 } },
    ]),
    // The radio menu as a wheel (apps\slopcast radiowheel.rs): the parser's
    // tree load, the stream it reads, the radial panel's step. Not core:
    // a miss turns only SLOPCAST_WHEEL off.
    func("UI_LOAD_TREE", 0x115900, "wheel", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 55 41 54 56 57 53 48 83 EC 30 48 89 D7 65 48 8B 14 25 58 00 00 00", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "4C 89 F1 4C 89 FA E8 ?? ?? ?? ?? 49 89 C7 48 85 C0", pick: Pick::Rel { disp: 7, end: 11 } },
    ]),
    func("STREAM_READ", 0x51d2260, "wheel", &[
        Sig { scope: Scope::Code, pattern: "56 57 55 53 48 83 EC 28 44 8B 49 20", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "41 B8 04 00 00 00 4C 89 CF E8 ?? ?? ?? ?? 89 C1", pick: Pick::Rel { disp: 10, end: 14 } },
    ]),
    func("STREAM_SEEK", 0x115720, "wheel", &[
        Sig { scope: Scope::Code, pattern: "56 57 48 83 EC 28 89 D0 48 63 F2 48 8B 51 18", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "E8 ?? ?? ?? ?? 83 3F 01 0F 94 C0 48 83 C4 38 5F", pick: Pick::Rel { disp: 1, end: 5 } },
    ]),
    func("RADIAL_NAVIGATE", 0x2a42b60, "wheel", &[
        Sig { scope: Scope::Code, pattern: "56 57 53 48 83 EC 60 C5 F8 29 74 24 ?? 48 89 CF 41 8B 40 0C", pick: Pick::At(0) },
    ]),
    // The converter that makes a panel's children from a list: its first run,
    // its run for a change, and what it gives the focus with.
    func("LIST_CONVERT", 0x100c570, "wheel", &[
        Sig { scope: Scope::Code, pattern: "41 56 56 57 55 53 48 83 EC 30 4C 8D 74 24 ?? 48 89 CE", pick: Pick::At(0) },
    ]),
    func("LIST_CHANGED", 0x1b0f490, "wheel", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 54 56 57 55 53 48 83 EC 40 48 8D 74 24 ??", pick: Pick::At(0) },
    ]),
    // The same two of the converter that makes a scrolling list's tiles.
    func("ROW_CONVERT", 0x5a54d30, "wheel", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 54 56 57 55 53 48 81 EC 10 01 00 00 48 8D 7C 24 30 48 89 CE 4D 89 C6 49 89 D7 48 89 F9", pick: Pick::At(0) },
    ]),
    func("ROW_CHANGED", 0x22e4180, "wheel", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 55 41 54 56 57 55 53 48 81 EC 88 00 00 00 4C 8D 7C 24 28 49 89 CE 4C 89 CB 4D 89 C4 48 89 D7 4C 89 F9", pick: Pick::At(0) },
    ]),
    // An element's `Visible`, with what its bindings are told.
    func("SET_VISIBLE", 0xb844a0, "wheel", &[
        Sig { scope: Scope::Code, pattern: "56 48 83 EC 20 38 91 54 01 00 00 75 06 48 83 C4 20 5E C3 88 91 54 01 00 00 BA A2 06 A8 E1", pick: Pick::At(0) },
    ]),
    // What a menu does with a stick's two axes.
    func("ANALOG_UPDATE", 0x2251970, "wheel", &[
        Sig { scope: Scope::Code, pattern: "41 56 56 57 55 53 48 81 EC 90 00 00 00 C5 F8 29 BC 24 80 00 00 00 C5 F8 29 74 24 70 48 89 CE 48 8B 49 08 4C 89 CB 4C 89 C7", pick: Pick::At(0) },
    ]),
    func("LIST_FOCUS", 0x22e4460, "wheel", &[
        Sig { scope: Scope::Code, pattern: "56 57 48 83 EC 28 89 D7 48 8D 54 24 ?? 44 89 C6 C7 02 21 BB 17 2E", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "89 F2 41 89 F0 48 83 C4 30 5B 5F 5E E9 ?? ?? ?? ??", pick: Pick::Rel { disp: 13, end: 17 } },
    ]),
    // New station slots (apps\slopcast radiometa.rs, RADIO-FEATURES.md
    // "The metadata loader"): the station build and its done flag, the
    // audio metadata managers, the chunk load and the two calls after it,
    // and the memory device's file name. Not core: a miss leaves
    // our stations out of the game, and nothing else. Signatures from the exe of build 1794606036.
    func("STATIONS_BUILD", 0x1dff060, "slots", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 56 57 53 48 81 EC E0 00 00 00 48 8B 3D ?? ?? ?? ?? 48 8D 9C 24 ?? ?? ?? ?? 48 89 CE 31 D2 45 31 C0 45 31 F6 48 89 D9 E8 ?? ?? ?? ?? C5 F8 57 C0 48 B8 84 02 00 00 FF FF FF FF", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "48 83 EC 38 48 89 CE E8 ?? ?? ?? ?? B9 02 00 00 00", pick: Pick::Rel { disp: 8, end: 12 } },
    ]),
    global("STATIONS_BUILT", 0x75918a0, "slots", &[
        Sig { scope: Scope::Code, pattern: "C6 05 ?? ?? ?? ?? 00 C6 05 ?? ?? ?? ?? 00 48 89 05 ?? ?? ?? ?? 48 83 EC 20", pick: Pick::Rel { disp: 2, end: 7 } },
        Sig { scope: Scope::Code, pattern: "80 3D ?? ?? ?? ?? 00 48 89 05 ?? ?? ?? ?? 0F 85 ?? ?? ?? ?? 48 83 EC 20", pick: Pick::Rel { disp: 2, end: 7 } },
    ]),
    func("META_MANAGER", 0x4ddb100, "slots", &[
        Sig { scope: Scope::Code, pattern: "E8 ?? ?? ?? ?? 83 B8 CC 00 00 00 00 74 ?? B9 04 00 00 00", pick: Pick::Rel { disp: 1, end: 5 } },
        Sig { scope: Scope::Code, pattern: "B9 04 00 00 00 E8 ?? ?? ?? ?? 49 8B 55 08 48 89 C1", pick: Pick::Rel { disp: 6, end: 10 } },
    ]),
    func("META_LOAD_CHUNK", 0x1bd3030, "slots", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 41 54 56 57 55 53 48 81 EC 60 02 00 00 40 8A AC 24 ?? ?? ?? ??", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "4D 89 E8 45 31 C9 C6 44 24 ?? 00 E8 ?? ?? ?? ?? 84 C0", pick: Pick::Rel { disp: 12, end: 16 } },
    ]),
    func("META_CHUNK_FIXUP", 0x1947630, "slots", &[
        Sig { scope: Scope::Code, pattern: "56 48 83 EC 20 48 89 CE E8 ?? ?? ?? ?? 83 F8 FF 74 ?? 89 C0", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "80 7E 0F 00 48 0F 48 D6 E8 ?? ?? ?? ?? 48 8B 16", pick: Pick::Rel { disp: 9, end: 13 } },
    ]),
    func("META_CHUNK_NOTIFY", 0x19804c0, "slots", &[
        Sig { scope: Scope::Code, pattern: "56 57 48 83 EC 28 48 89 D6 89 CF E8 ?? ?? ?? ?? 48 89 C1 48 89 F2 E8 ?? ?? ?? ?? 89 F9 89 C2 41 B0 01", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "48 0F 48 D6 E8 ?? ?? ?? ?? 48 83 C6 28 48 83 C7 D8", pick: Pick::Rel { disp: 5, end: 9 } },
    ]),
    func("MEMORY_FILE_NAME", 0x14e7eb0, "slots", &[
        Sig { scope: Scope::Code, pattern: "41 57 41 56 56 57 55 53 48 83 EC 38 4C 8B BC 24 ?? ?? ?? ?? 40 8A AC 24 ?? ?? ?? ?? 4C 89 CF", pick: Pick::At(0) },
        Sig { scope: Scope::Code, pattern: "4C 89 F1 48 89 44 24 ?? E8 ?? ?? ?? ?? E8 ?? ?? ?? ?? 4C 8D 05 ?? ?? ?? ??", pick: Pick::Rel { disp: 9, end: 13 } },
    ]),
];
