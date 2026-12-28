# Read-only: decode the title's audio metadata chunks (audio.rpf/core.metadata.rpf).
#
# Extract the archive first (openrage, read-only):
#   openrage --game <game dir> extract audio.rpf/core.metadata.rpf -o <dir>
# (without a name list the entry shows as audio.rpf/entries/000014_224809cfb0444ed7.rpf)
#
#   python audiometa.py <dir with the .bin chunks>            chunk summary + station records
#   python audiometa.py <dir> --json out.json                 also write every record as JSON
#   python audiometa.py <dir> --station 5a9bf03c [...]        a station's track lists and tracks
#   python audiometa.py <dir> --sound 73a83238 [...]          a sound and its children, as a tree
#   python audiometa.py <dir> --schedule f3992334 [...]       a station's category rotation, decoded
#   python audiometa.py <dir> --selector b753f2c3 [...]       any selector (class 0x1f): its targets and conditions
#
# Chunk layout (all little-endian), the shape of GTA V's .rel files:
#   u32 type, u32 data length, data (begins with the version word 0x045a88ea),
#   u32 name-table length + bytes, u32 length + bytes (a second table),
#   u32 index count, count x {u32 name hash, u32 data offset},
#   three lists, each u32 count + file positions (data offset + 8):
#     A (chunk 6: 2001 entries), B (sounds: every wave-container hash field,
#     e.g. SimpleSound +2), C (sounds: other hash fields, often -1),
#   u32 pool count, pool count x {u32 hash, u32 manager mask}: the reference pool,
#   u32 count + positions of every reference field (file-relative).
# The music (0x56), sounds (0xa6) and chunk-17 (0x1a) chunks parse to the
# last byte this way; the other chunk types have other trailers.
# A reference field holds a pool position; pool[i] = (hash, mask), and the hash
# is the index key of the target in the manager the mask names (4 = the music
# chunk, chunk 6; 2 = the sounds chunk, type 0xa6; 32 = chunk 17; 256, 16, 64
# also occur). At load the title adds the manager (bits 20-23) and file
# (bits 24-31): t+0x4e66290.
# The pool lists each target once, in order of first use: walk the reference
# fields in file order and every target not seen before takes the next pool
# position (checked on the sounds chunk: all 363,162 fields, 198,193 entries,
# none unused). So a sound's "child numbers" are pool positions like any other
# reference, and a writer appends {hash, mask} and the field's position.
# A sounds-chunk object stores its children right after itself (depth first),
# so a shared child appears where it was first written, not after each parent.
# Station records are class-0x10 objects in the music chunk (type 0x56):
#   +0 u8 class 0x10, +1 u32 flags (0xaaaaa0XX; 0x04 locked, 0x10 hidden),
#   +8 u32 station id, +0xc u32, +0x10 f32 (-2.0 or 0.0: probably a volume),
#   +0x14.. references, +0x3c u32 track-list count, +0x40 count x 12 bytes
#   {ref -> track list (class 0x11), u32 -1, u32}. The in-memory record
#   (station object +0x360) is this object as loaded; t+0x12df1a0 walks the list.
# Track list (0x11): +0x8 ref -> class 0x1c, +0x44 ref -> track array (0x02):
#   +0x8 u32 count, +0xc refs -> track (0x0f): +0x8 key, +0xc ref -> sound
#   (class 0x08 in the sounds chunk; u32 at +15 = length in ms), +0x10 ref ->
#   track info (class 0x0c; +0xc the track's name as text, music tracks only).
import sys, os, glob, struct, json, collections

KIND_MUSIC = 4


def u16(b, o):
    return b[o] | b[o + 1] << 8


def u32(b, o):
    return struct.unpack_from("<I", b, o)[0]


class Chunk:
    def __init__(self, path):
        b = open(path, "rb").read()
        self.name = os.path.basename(path)
        self.type = u32(b, 0)
        n = u32(b, 4)
        self.data = b[8:8 + n]
        self.index, self.pool, self.refpos, self.ok = {}, [], set(), False
        p = 8 + n
        try:
            p += 4 + u32(b, p)
            p += 4 + u32(b, p)
            count = u32(b, p)
            p += 4
            if count > 5_000_000:
                return
            for i in range(count):
                k, o = struct.unpack_from("<II", b, p + 8 * i)
                self.index.setdefault(k, o)
            p += 8 * count
            for _ in range(3):          # lists A, B, C
                p += 4 + 4 * u32(b, p)
            pool = u32(b, p)
            if pool < 5_000_000 and p + 4 + 8 * pool <= len(b):
                self.pool = [struct.unpack_from("<II", b, p + 4 + 8 * i) for i in range(pool)]
                p += 4 + 8 * pool
                refs = u32(b, p)
                if p + 4 + 4 * refs <= len(b):
                    # file-relative positions of every reference field (data offset + 8)
                    self.refpos = {x - 8 for x in struct.unpack_from(f"<{refs}I", b, p + 4)}
            self.ok = True
        except struct.error:
            pass
        offs = sorted(set(self.index.values()))
        self.ends = {o: (offs[i + 1] if i + 1 < len(offs) else n) for i, o in enumerate(offs)}
        self.key_at = {o: k for k, o in self.index.items()}

    def length(self, o):
        return self.ends[o] - o


def load(d):
    return [Chunk(f) for f in sorted(glob.glob(os.path.join(d, "*.bin")))]


def stations(g):
    for o in sorted(g.ends):
        d = g.data
        if d[o] == 0x10 and d[o + 2:o + 5] == b"\xa0\xaa\xaa" and d[o + 5:o + 8] == b"\0\0\0":
            yield o


def visible(flags):
    return (flags & 0x0C) != 0x04 and (flags & 0x30) != 0x10


def resolver(chunks, g):
    """ref -> (chunk, offset) through g's pool, in the manager its mask names."""
    sounds = next((c for c in chunks if c.type == 0xA6 and c.pool), None)

    def res(v):
        if v == 0xFFFFFFFF or v >= len(g.pool):
            return None, None
        h, mask = g.pool[v]
        order = [g] if mask == KIND_MUSIC else [sounds] if mask == 2 and sounds else chunks
        for c in order:
            if h in c.index:
                return c, c.index[h]
        return None, None
    return res


def show_station(chunks, g, sid):
    res, d = resolver(chunks, g), g.data
    r = next((o for o in stations(g) if u32(d, o + 8) == sid), None)
    if r is None:
        print(f"{sid:08x}: no record")
        return
    n = u32(d, r + 0x3C)
    print(f"== {sid:08x} flags {d[r + 1]:#04x} {'menu' if visible(d[r + 1]) else 'hidden'}: {n} track lists")
    for i in range(n):
        _, tl = res(u32(d, r + 0x40 + 12 * i))
        if tl is None:
            continue
        # +0x44 -> track array (0x02); when it doesn't resolve, the tracks are
        # inline: u16 count at +0x48, refs from +0x4c (t+0x12df30d)
        _, arr = res(u32(d, tl + 0x44)) if tl + 0x44 in g.refpos else (None, None)
        if arr is not None:
            count, first = u32(d, arr + 8), arr + 0xC
        else:
            count, first = u16(d, tl + 0x48), tl + 0x4C
        print(f"  list {i}: key {g.key_at[tl]:08x}, {count} tracks{'' if arr is not None else ' (inline)'}")
        for j in range(count):
            _, tr = res(u32(d, first + 4 * j))
            if tr is None:
                continue
            sc, so = res(u32(d, tr + 0xC))
            _, info = res(u32(d, tr + 0x10))
            ms = u32(sc.data, so + 15) if sc is not None and sc is not g else 0
            name = d[info + 0xC:info + 0x4C].split(b"\0")[0].decode("ascii", "replace") if info is not None else ""
            print(f"    {g.key_at[tr]:08x} {ms // 60000}:{ms // 1000 % 60:02d} {name}")


# Sound header, read by t+0x4ed7230 into a settings block. Every sounds-chunk
# object starts: u8 class, u16 mask M. M bit 0 clear: no header, the body starts
# at +2 (the u16 was class + one body byte). M bit 0 set: one mask byte follows
# for each set bit 1..11 of M, in bit order; then, group by group and bit by bit,
# a field for each set bit of that group's mask. Bits 12-15 of M are unused.
# HEADER[group][bit] = (size, settings offset, name). The names follow GTA V's
# header order and the value ranges; pan and speaker mask are confirmed (channel
# sounds, and the pan table after the channel sound's vtable).
_U = None
HEADER = {
    1: [(8, 0x0e, "tristate flags, 2 bits each (0b10 = not set)"), (4, 0x16, "flags"),
        (2, 0x1a, "volume, mB"), (2, 0x1c, "volume variance"), (2, 0x1e, "pitch, cents"),
        (2, 0x20, "pitch variance"), (2, 0x22, _U), (2, 0x24, _U)],
    2: [(2, 0x26, "pan, degrees"), (2, 0x28, "pan variance"), (2, 0x2a, "pre-delay, ms"),
        (2, 0x2c, "pre-delay variance"), (4, 0x2e, "start offset"), (4, 0x32, "start offset variance"),
        (2, 0x36, "attack, ms"), (2, 0x38, "release, ms")],
    3: [(2, 0x3a, "doppler factor?"), (2, 0x3c, _U), (4, 0x3e, "category hash"),
        (2, 0x42, "low-pass cutoff, Hz"), (2, 0x44, "low-pass variance"), (2, 0x46, "high-pass cutoff, Hz"),
        (2, 0x48, "high-pass variance"), (1, 0x4a, _U)],
    4: [(4, 0x4b, "volume curve hash"), (2, 0x4f, "volume curve scale"), (1, 0x51, "volume curve plateau"),
        (2, 0x52, _U), (2, 0x54, _U), (4, 0x56, _U), (1, 0x5a, "speaker mask (1 = front left, 2 = front right)"),
        (1, 0x5b, "effect route?")],
    5: [(1, 0x5c, _U)] + [(4, 0x5d + 4 * i, _U) for i in range(7)],
    6: [(4, 0x79 + 4 * i, _U) for i in range(8)],
    7: [(4, 0x99 + 4 * i, _U) for i in range(8)],
    8: [(4, 0xb9, _U), (4, 0xbd, _U), (4, 0xc1, _U), (4, 0xc5, _U),
        (2, 0xc9, _U), (2, 0xcb, _U), (2, 0xcd, _U), (2, 0xcf, _U)],
    9: [(2, 0xd1, _U), (2, 0xd3, _U), (2, 0xd5, _U), (2, 0xd7, _U),
        (2, 0xd9, _U), (1, 0xdb, _U), (2, 0xdc, _U), (1, 0xde, _U)],
    10: [(2, 0xdf + 2 * i, _U) for i in range(8)],
    11: [(2, 0xef, _U), (2, 0xf1, _U), (4, 0xf3, _U), (2, 0xf7, _U), (1, 0xf9, _U), (4, 0xfa, _U)],
}


def sound_header(d, o):
    """-> ({(group, bit): value}, offset of the class-specific body)"""
    m = struct.unpack_from("<H", d, o + 1)[0]
    if not m & 1:
        return {}, o + 2
    p, masks = o + 3, []
    for g in range(1, 12):
        if m & (1 << g):
            masks.append((g, d[p]))
            p += 1
    fields = {}
    for g, mk in masks:
        for b in range(8):
            if mk & (1 << b):
                if b >= len(HEADER[g]):
                    raise ValueError(f"header bit G{g}.{b} has no field")
                n = HEADER[g][b][0]
                fields[(g, b)] = int.from_bytes(d[p:p + n], "little")
                p += n
    return fields, p


def sound_tree(chunks, c, o, depth=0, seen=None):
    """print a sounds-chunk object and, through its reference fields, its children"""
    seen = set() if seen is None else seen
    d = c.data
    print(f"{'  ' * depth}{c.key_at.get(o, 0):08x} @{o:#x} class {d[o]:#04x} len {c.length(o)}")
    try:
        fields, body = sound_header(d, o)
        for (g, b), v in fields.items():
            print(f"{'  ' * depth}  . G{g}.{b} {HEADER[g][b][2] or 'unknown'} = {v:#x}")
        print(f"{'  ' * depth}  . body {d[body:c.ends[o]].hex(' ')}")
    except (ValueError, IndexError):
        pass
    if o in seen:
        return
    seen.add(o)
    res = resolver(chunks, c)
    for x in sorted(x for x in c.refpos if o <= x < c.ends[o]):
        rc, ro = res(u32(d, x))
        if rc is c:
            sound_tree(chunks, c, ro, depth + 1, seen)
        elif rc is not None:
            print(f"{'  ' * (depth + 1)}-> {rc.name[:6]} @{ro:#x}")

# Station scheduler (see docs/RADIO-FEATURES.md, "How the pick works"). Station
# +0x18 -> transitions (0x1e): +0x08 default selector, +0x0c count, then
# {category, selector} pairs. Selector (0x1f): +0x05 u8 count, then {category,
# u32 n, n condition refs}. t+0x1cb910 evaluates a condition by class; a
# condition whose flags byte has low bits 01 multiplies the OTHER candidates.
# Class 0x05 is an if/else switch (t+0x50865c0): +8 test, +0xc then, +0x10 else.
# Curves are in the chunk of type 0x19: class 4 piecewise linear, class 6 table.
def f32(b, o):
    return struct.unpack_from("<f", b, o)[0]


def pjoaat(text):
    # Hash namespace 0x12 (speech contexts, t+0x115a90): joaat over the lower-cased
    # text without the final mixing step.
    h = 0
    for c in text.lower().replace("\\", "/").encode():
        h = (h + c) & 0xFFFFFFFF
        h = (h + (h << 10)) & 0xFFFFFFFF
        h ^= h >> 6
    return h


# The class-0x1d DJ items and the speech context each asks the DJ's voice for (t+0x245a1a0).
DJ_ITEMS = {
    0xE1FF3928: "general intro (DJ_INTRO)",
    0x8C521F20: "general outro (DJ_OUTRO)",
    0x14398F13: "intro for this song (DJ_INTRO_<song>)",
    0xA838719F: "outro for this song (DJ_OUTRO_<song>)",
    0x826C1FD1: "time of day (DJ_TOD_MORNING/AFTERNOON/EVENING/NIGHT, by game hour)",
    0x3F7364C0: "weather (DJ_WEATHER_BAD, or DJ_WEATHER_GOOD 9:00-15:59)",
    0xA69CD028: "lead-in to the next category (its +0x14 context: DJ_TO_ADS, DJ_TO_NEWS, ...)",
    0x737DAD87: "base item, the others' fallback",
}
DJ_CONTEXTS = {pjoaat(n): n for n in (
    "DJ_INTRO", "DJ_OUTRO", "DJ_TO_ADS", "DJ_TO_NEWS", "DJ_TO_WEATHER", "DJ_TO_TALK", "DJ_TO_DAY", "DJ_TO_NIGHT",
    "DJ_TOD_MORNING", "DJ_TOD_AFTERNOON", "DJ_TOD_EVENING", "DJ_TOD_NIGHT", "DJ_WEATHER_BAD", "DJ_WEATHER_GOOD")}


def voice(chunks, h):
    # A voice in the speech chunk: u32 n, n x {u32 context hash, u16, u16 line count}, u32 0.
    for c in chunks:
        if c.type == 0x12 and h in c.index:
            o, d = c.index[h], c.data
            n = u32(d, o)
            if 4 + 8 * n <= c.ends[o] - o:
                return {u32(d, o + 4 + 8 * i): u16(d, o + 10 + 8 * i) for i in range(n)}
    return None


def show_schedule(chunks, g, sid=None, sels=()):
    res, d = resolver(chunks, g), g.data
    curves = next((c for c in chunks if c.type == 0x19), None)

    def key(v):
        if v == 0xFFFFFFFF:
            return "none"
        c, o = res(v)
        return f"{c.key_at[o]:08x}" if c is not None else "-"

    def curve(v):
        o = curves.index.get(g.pool[v][0]) if curves and v < len(g.pool) else None
        if o is None:
            return f"curve {v:#x}?"
        b, n = curves.data, u32(curves.data, o + 0x10)
        if b[o] == 4:
            return "curve " + " ".join(f"({f32(b, o + 0x14 + 8 * i):g},{f32(b, o + 0x18 + 8 * i):g})" for i in range(n))
        if b[o] == 6:
            return f"table[{f32(b, o + 8):g}..{f32(b, o + 0xC):g}] " + " ".join(f"{f32(b, o + 0x14 + 4 * i):g}" for i in range(n))
        return f"curve class {b[o]:#x}"

    def dj(o):
        # class 0x38, the station's DJ: +8 voice ref, then the DJ's own artist entries
        vh = g.pool[u32(d, o + 8)][0] if u32(d, o + 8) < len(g.pool) else 0
        lines = voice(chunks, vh)
        print(f"  DJ {g.key_at[o]:08x}: artists {'/'.join(artist_names(o)) or '(none)'}, voice {vh:08x}"
              + (f", {len(lines)} contexts" if lines is not None else ", voice not found"))
        if lines:
            known = ", ".join(f"{DJ_CONTEXTS[h]} {lines[h]}" for h in DJ_CONTEXTS if h in lines)
            songs = {pjoaat(f"DJ_{w}_{n}"): w for n in song_names() for w in ("INTRO", "OUTRO")}
            per = collections.Counter(songs[h] for h in lines if h in songs)
            rest = sum(h not in DJ_CONTEXTS and h not in songs for h in lines)
            print(f"    lines: {known}")
            print(f"    song intros {per['INTRO']}, song outros {per['OUTRO']}, unknown {rest}")

    def song_names():
        return [bytes(d[o + 0xC:o + 0x4C]).split(b"\0")[0].decode() for o in g.ends if d[o] == 0x0C]

    def artist_names(o):
        names = []
        for i in range(u16(d, o + 0xC)):
            a, q = res(u32(d, o + 0x10 + 4 * i))
            names.append(bytes(d[q + 5:q + 0x45]).split(b"\0")[0].decode() if a is g else "?")
        return names

    def artists(v):
        # class 0x38 (a DJ): u16 count at +0xc, artist refs (class 0x07: name at +5) from +0x10.
        # No ref (-1): the station's own DJ, record +0x1c (t+0x149dbd0).
        if v == 0xFFFFFFFF:
            return "the station's DJ (+0x1c)"
        c, o = res(v)
        if c is not g or d[o] != 0x38:
            return key(v)
        return "/".join(artist_names(o)) or "(no artists)"

    def cond(v, depth):
        c, o = res(v)
        if c is not g:
            return [f"-> {key(v)} (not a game object)"]
        cl, F, R = d[o], (lambda i: f32(d, o + i)), (lambda i: u32(d, o + i))
        ab = lambda i: f"? {F(i):g} : {F(i + 4):g}"
        if cl == 0x05:
            t, a, b = R(8), R(12), R(16)
            out = [f"if {cond(t, depth)[0] if t != 0xFFFFFFFF else '-'}:"]
            out += ["  " + x for x in (cond(a, depth + 1) if a != 0xFFFFFFFF else ["(nothing)"])]
            out += ["else:"] + ["  " + x for x in (cond(b, depth + 1) if b != 0xFFFFFFFF else ["(nothing)"])]
            return out
        text = {
            0x21: lambda: f"x {F(8):g}",
            0x23: lambda: f"count(cat {key(R(8))}) -> {curve(R(12))}",
            0x24: lambda: f"secs since cat {key(R(8))} -> {curve(R(12))}",
            0x25: lambda: f"flagged track pending {ab(8)}",
            0x26: lambda: f"player tuned here {ab(8)}",
            0x27: lambda: f"clock hour -> {curve(R(8))}",
            0x28: lambda: f"secs since item {key(R(8))} -> {curve(R(12))}, else {F(16):g}",
            0x29: lambda: f"item {key(R(8))} playing {ab(12)}",
            0x2C: lambda: f"station+0x370 is {key(R(8))} {ab(12)}",
            0x2D: lambda: f"newest queued is {key(R(8))} {ab(12)}",
            0x2E: lambda: f"queued after current is {key(R(8))} {ab(12)}",
            0x31: lambda: f"cat {key(R(8))} just played its list's last track {ab(12)}",
            0x32: lambda: f"cat {key(R(8))} just played its list's last track {ab(12)}",
            0x34: lambda: f"current track is by {artists(R(8))} {ab(12)}",
            0x35: lambda: f"next track is by {artists(R(8))} {ab(12)}",
            0xC4: lambda: f"track table has a flagged track ({R(8)} refs)",
            0xC5: lambda: " or ".join(t for t, m in (("DJ outro runs past the track's end", (d[o + 1] & 0xC) == 4),
                                                     ("DJ intro starts before the next track", (d[o + 1] & 0x30) == 0x10)) if m)
                          + f" {ab(8)}",
        }.get(cl, lambda: f"class {cl:#x} {d[o + 8:g.ends[o]].hex(' ')}")()
        if d[o + 1] & 3 == 1 and cl != 0xC4:
            text += "   [scales the others]"
        return [text]

    def selector(v, label):
        c, o = res(v)
        print(f"  {label}: selector {key(v)}")
        if c is g and d[o] == 0x1F:
            entries(o)

    def entries(o):
        p = o + 8
        for _ in range(d[o + 5]):
            n = u32(d, p + 4)
            c, t = res(u32(d, p))
            note = f"  ({DJ_ITEMS.get(u32(d, t + 8), 'DJ item')})" if c is g and d[t] == 0x1D else ""
            print(f"    -> {key(u32(d, p))}{note}")
            for j in range(n):
                for line in cond(u32(d, p + 8 + 4 * j), 0):
                    print(f"         {line}")
            p += 8 + 4 * n

    for k in sels:
        o = g.index.get(k)
        if o is None:
            print(f"{k:08x}: no game object")
        elif d[o] != 0x1F:
            print(f"{k:08x}: class {d[o]:#x}, not a selector (0x1f)")
        else:
            print(f"== selector {k:08x}")
            entries(o)
    if sid is None:
        return
    r = next((o for o in stations(g) if u32(d, o + 8) == sid), None)
    if r is None:
        print(f"{sid:08x}: no record")
        return
    print(f"== {sid:08x} schedule (default category {key(u32(d, r + 0x50))})")
    v = u32(d, r + 0x1C)
    c, o = res(v)
    if c is g and d[o] == 0x38:
        dj(o)
    elif c is g and d[o] == 0x1F:
        selector(v, "DJ (+0x1c), drawn from")
        p, seen = o + 8, set()
        for _ in range(d[o + 5]):
            a, q = res(u32(d, p))
            if a is g and d[q] == 0x38 and q not in seen:
                seen.add(q)
                dj(q)
            p += 8 + 4 * u32(d, p + 4)
    for off, label in ((0x24, "DJ intro lines (+0x24)"), (0x28, "DJ outro lines (+0x28)")):
        c, o = res(u32(d, r + off))
        if c is g and d[o] == 0x1F:
            selector(u32(d, r + off), label)
    c, t = res(u32(d, r + 0x18))
    if c is not g or d[t] != 0x1E:
        print("  no transitions")
        return
    selector(u32(d, t + 8), "default")
    for i in range(u32(d, t + 0xC)):
        selector(u32(d, t + 0x14 + 8 * i), f"after {key(u32(d, t + 0x10 + 8 * i))}")


def main():
    chunks = load(sys.argv[1])
    if "--sound" in sys.argv:
        snd = next(c for c in chunks if c.type == 0xA6 and c.pool)
        for k in sys.argv[sys.argv.index("--sound") + 1:]:
            sound_tree(chunks, snd, snd.index[int(k, 16)])
        return
    if "--schedule" in sys.argv:
        g = next(c for c in chunks if c.type == 0x56)
        for s in sys.argv[sys.argv.index("--schedule") + 1:]:
            show_schedule(chunks, g, int(s, 16))
        return
    if "--selector" in sys.argv:
        g = next(c for c in chunks if c.type == 0x56)
        show_schedule(chunks, g, sels=[int(s, 16) for s in sys.argv[sys.argv.index("--selector") + 1:]])
        return
    if "--station" in sys.argv:
        g = next(c for c in chunks if c.type == 0x56)
        for s in sys.argv[sys.argv.index("--station") + 1:]:
            show_station(chunks, g, int(s, 16))
        return
    for c in chunks:
        print(f"{c.name[:6]} type {c.type:#06x} objects {len(c.index):>7} pool {len(c.pool):>6}")
    g = next(c for c in chunks if c.type == 0x56)
    out = []
    for o in stations(g):
        d, L = g.data, g.length(o)
        words = struct.unpack_from(f"<{L // 4}I", d, o)
        rec = {"offset": o, "key": g.key_at[o], "flags": d[o + 1], "id": u32(d, o + 8),
               "len": L, "visible": visible(d[o + 1]), "words": [f"{w:08x}" for w in words]}
        out.append(rec)
    vis = [r for r in out if r["visible"]]
    flags = collections.Counter(r["flags"] for r in out)
    print(f"\n{len(out)} station records; {len(vis)} visible; flags {dict((hex(k), v) for k, v in sorted(flags.items()))}")
    for r in out:
        print(f"{r['id']:08x} flags {r['flags']:#04x} len {r['len']:>3} {'menu' if r['visible'] else ''}")
    if "--json" in sys.argv:
        json.dump(out, open(sys.argv[sys.argv.index("--json") + 1], "w"), indent=0)


if __name__ == "__main__":
    main()
