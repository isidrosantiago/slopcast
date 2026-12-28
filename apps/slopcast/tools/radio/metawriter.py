# Write the title's audio metadata chunks (the format audiometa.py reads).
#
#   python metawriter.py roundtrip <dir with .bin chunks> [...]
#       read every chunk with the standard trailer, write it again, and check
#       that the bytes are identical and that audiometa.py reads the same objects
#   python metawriter.py testpack <core dir> <out.bin> [options, see main]
#       a chunk with one new station, a copy of a base one
#   python metawriter.py slots <core dir> <out.bin> <game.object> [...]
#       the chunk the mod builds for packs with these objects; it is what
#       radiochunk.rs is tested against (apps/slopcast/src/testdata/slots-*.bin)
#
# A chunk is modelled as objects, not bytes: each object keeps its index key,
# its raw bytes, and its reference fields as (target hash, manager mask) rather
# than pool positions. Writing lays the objects out in order and rebuilds
# everything derived from them, with the rules found in the shipped chunks
# (all 23 chunks of core.metadata.rpf and story000.metadata.rpf):
#
#   - data = version word 0x045a88ea, then the objects back to back (no padding);
#   - index: one {hash, data offset} per object, sorted by (hash & 0xff, hash);
#   - lists A, B, C: file positions (data offset + 8), ascending;
#   - pool: each reference target once, in order of first use, walking the
#     reference fields in file order;
#   - reference positions: file positions, ascending.
#
# Only chunks with the standard trailer are handled (names, table 2, index,
# A, B, C, pool, reference positions): the music chunk (0x56), sounds (0xa6)
# and 0x1a/0x29/0x14 chunks. The name table and table 2 are kept as opaque
# bytes; a new chunk gets empty ones (a u32 count of 0 each).
import sys, os, struct, bisect, tempfile

VERSION = 0x045A88EA
EMPTY_TABLE = struct.pack("<I", 0)
# manager masks of pool entries
MUSIC, SOUNDS, CHUNK17 = 4, 2, 32


def u32(b, o):
    return struct.unpack_from("<I", b, o)[0]


def u16(b, o):
    return struct.unpack_from("<H", b, o)[0]


def joaat(text):
    h = 0
    for ch in text.lower().encode():
        h = (h + ch) & 0xFFFFFFFF
        h = (h + (h << 10)) & 0xFFFFFFFF
        h ^= h >> 6
    h = (h + (h << 3)) & 0xFFFFFFFF
    h ^= h >> 11
    return (h + (h << 15)) & 0xFFFFFFFF


class Obj:
    """One indexed object: key, raw bytes, reference fields and A/B/C marks
    (all positions relative to the object's start)."""

    def __init__(self, key, raw, refs=None, marks=None):
        self.key = key
        self.raw = bytearray(raw)
        self.refs = dict(refs or {})            # rel -> (hash, mask)
        self.marks = {L: list((marks or {}).get(L, ())) for L in "ABC"}

    @property
    def cls(self):
        return self.raw[0]

    def u32(self, rel):
        return u32(self.raw, rel)

    def set_u32(self, rel, v):
        struct.pack_into("<I", self.raw, rel, v & 0xFFFFFFFF)

    def set_ref(self, rel, target, mask=MUSIC):
        """Point the field at rel to the object `target` (a hash) of manager `mask`."""
        self.refs[rel] = (target, mask)

    def copy(self, key=None):
        return Obj(self.key if key is None else key, self.raw, self.refs, self.marks)


class Model:
    def __init__(self, type, objs=(), names=EMPTY_TABLE, table2=EMPTY_TABLE, head=None):
        self.type = type
        self.objs = list(objs)
        self.names = names                      # bytes, without the u32 length
        self.table2 = table2
        self.head = struct.pack("<I", VERSION) if head is None else head

    def by_key(self):
        return {o.key: o for o in self.objs}


def read(path):
    b = open(path, "rb").read()
    type, n = u32(b, 0), u32(b, 4)
    data = b[8:8 + n]
    p = 8 + n
    tables = []
    for _ in range(2):
        L = u32(b, p)
        tables.append(b[p + 4:p + 4 + L])
        p += 4 + L
    count = u32(b, p)
    index = [struct.unpack_from("<II", b, p + 4 + 8 * i) for i in range(count)]
    p += 4 + 8 * count
    lists = {}
    for L in "ABC":
        c = u32(b, p)
        lists[L] = struct.unpack_from(f"<{c}I", b, p + 4)
        p += 4 + 4 * c
    c = u32(b, p)
    pool = [struct.unpack_from("<II", b, p + 4 + 8 * i) for i in range(c)]
    p += 4 + 8 * c
    c = u32(b, p)
    refpos = struct.unpack_from(f"<{c}I", b, p + 4)
    p += 4 + 4 * c
    if p != len(b):
        raise ValueError(f"{os.path.basename(path)}: not the standard trailer ({len(b) - p} bytes left)")

    index.sort(key=lambda e: e[1])
    offs = [o for _, o in index]
    head = data[:offs[0]] if offs else data
    objs = []
    for i, (k, o) in enumerate(index):
        end = offs[i + 1] if i + 1 < len(offs) else n
        objs.append(Obj(k, data[o:end]))

    def owner(fp):
        d = fp - 8
        i = bisect.bisect_right(offs, d) - 1
        if i < 0:
            raise ValueError(f"position {fp:#x} before the first object")
        return objs[i], d - offs[i]

    for fp in refpos:
        ob, rel = owner(fp)
        ob.refs[rel] = pool[ob.u32(rel)]
    for L, ps in lists.items():
        for fp in ps:
            ob, rel = owner(fp)
            ob.marks[L].append(rel)
    return Model(type, objs, tables[0], tables[1], head)


def write(m):
    data = bytearray(m.head)
    at = []
    for ob in m.objs:
        at.append(len(data))
        data += ob.raw
    pool, slot, refpos = [], {}, []
    lists = {L: [] for L in "ABC"}
    for o, ob in zip(at, m.objs):
        for rel in sorted(ob.refs):
            t = ob.refs[rel]
            if t not in slot:
                slot[t] = len(pool)
                pool.append(t)
            struct.pack_into("<I", data, o + rel, slot[t])
            refpos.append(o + rel + 8)
        for L in "ABC":
            lists[L] += [o + rel + 8 for rel in ob.marks[L]]
    keys = [ob.key for ob in m.objs]
    if len(set(keys)) != len(keys):
        raise ValueError("duplicate object keys")
    index = sorted(zip(keys, at), key=lambda e: (e[0] & 0xFF, e[0]))

    out = bytearray(struct.pack("<II", m.type, len(data)))
    out += data
    for t in (m.names, m.table2):
        out += struct.pack("<I", len(t)) + t
    out += struct.pack("<I", len(index)) + b"".join(struct.pack("<II", k, o) for k, o in index)
    for L in "ABC":
        ps = sorted(lists[L])
        out += struct.pack(f"<I{len(ps)}I", len(ps), *ps)
    out += struct.pack("<I", len(pool)) + b"".join(struct.pack("<II", h, k) for h, k in pool)
    refpos.sort()
    out += struct.pack(f"<I{len(refpos)}I", len(refpos), *refpos)
    return bytes(out)


def roundtrip(path):
    """Read, write, compare bytes; then compare what audiometa.py reads."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import audiometa
    name = os.path.basename(path)
    try:
        m = read(path)
    except (ValueError, struct.error) as e:
        return f"{name}: skipped, not the standard trailer"
    orig = open(path, "rb").read()
    new = write(m)
    if new != orig:
        diff = next((i for i in range(min(len(new), len(orig))) if new[i] != orig[i]), min(len(new), len(orig)))
        return f"{name}: DIFFERENT at byte {diff:#x} (lengths {len(orig)} / {len(new)})"
    with tempfile.NamedTemporaryFile(suffix=".bin", delete=False) as f:
        f.write(new)
    try:
        a, b = audiometa.Chunk(path), audiometa.Chunk(f.name)
    finally:
        os.unlink(f.name)
    same = (a.index == b.index and a.pool == b.pool and a.refpos == b.refpos and a.data == b.data)
    return f"{name}: type {m.type:#x}, {len(m.objs)} objects, identical bytes, audiometa reads {'the same' if same else 'SOMETHING ELSE'}"


STATION_LIST, STATION, TRACK_LIST, TRACK_ARRAY, TRACK, CATEGORY = 0x0E, 0x10, 0x11, 0x02, 0x0F, 0x1C
RADIO_STATIONS_01 = joaat("RADIO_STATIONS_01")


def station_list(key, records):
    """Class 0x0e: flags, u8 count at +5, then one reference per record from +8."""
    raw = bytearray(b"\x0e\xaa\xaa\xaa\xaa" + bytes([len(records)]) + b"\0\0" + b"\0" * 4 * len(records))
    ob = Obj(key, raw)
    for i, r in enumerate(records):
        ob.set_ref(8 + 4 * i, r)
    return ob


def record_lists(rec):
    """A station record's track-list entries: (position of the ref, entry byte +8)."""
    return [(0x40 + 12 * i, rec.raw[0x40 + 12 * i + 8]) for i in range(rec.u32(0x3C))]


def core_music(core_dir):
    import glob
    for f in sorted(glob.glob(os.path.join(core_dir, "*.bin"))):
        b = open(f, "rb").read(8)
        if u32(b, 0) == 0x56:
            return read(f)
    raise SystemExit(f"no music chunk (type 0x56) in {core_dir}")


def test_pack(core, copy_id, name, slot=16, entry_flags=None):
    """A music chunk with RADIO_STATIONS_<slot> listing one new station:
    a copy of the base station `copy_id` under the id joaat(name), with copies of
    its track lists. Everything the lists point at stays in the base chunk."""
    base = next((o for o in core.objs if o.cls == STATION and o.u32(8) == copy_id), None)
    if base is None:
        raise SystemExit(f"no station record with id {copy_id:08x}")
    rec = base.copy(joaat(name))
    rec.set_u32(8, joaat(name))
    objs = []
    for i, (rel, _) in enumerate(record_lists(rec)):
        target, mask = rec.refs[rel]
        src = next(o for o in core.objs if o.key == target)
        lst = src.copy(joaat(f"{name}_LIST_{i:02d}"))
        objs.append(lst)
        rec.set_ref(rel, lst.key, MUSIC)
        if entry_flags is not None:
            rec.raw[rel + 8] = entry_flags
    lst = station_list(joaat(f"RADIO_STATIONS_{slot:02d}"), [rec.key])
    return Model(0x56, [lst, rec] + objs)


def slots_pack(core, objects):
    """What the mod loads for the packs with these `game.object`s (radiochunk.rs
    builds the same bytes): RADIO_STATIONS_16 with one hidden station each, the
    shape of the base station acbc6409, whose one track is 120 minutes long."""
    base = next(o for o in core.objs if o.cls == STATION and o.u32(8) == 0xACBC6409)
    lst = core.by_key()[base.refs[0x40][0]]
    objs, ids = [], []
    for i, ob in enumerate(objects):
        rec = base.copy(joaat(f"slopcast_station_{ob:08x}"))
        rec.set_u32(8, rec.key)
        rec.set_u32(0x0C, 24000 + 10 * i)       # the menu order; the base game ends at 23000
        rec.raw[1] |= 0x10                      # hidden, until the mod shows it
        tracks = lst.copy(joaat(f"slopcast_tracks_{ob:08x}"))
        rec.set_ref(0x40, tracks.key)
        objs += [rec, tracks]
        ids.append(rec.key)
    return Model(0x56, [station_list(joaat("RADIO_STATIONS_16"), ids)] + objs)


def verify(pack, core):
    """Walk the pack as the game does, resolving every reference in the pack
    first, then the base chunk. Returns the problems found (none = good)."""
    own, base = pack.by_key(), core.by_key()
    problems = []

    def get(ob, rel, want):
        h, mask = ob.refs.get(rel, (None, None))
        if h is None:
            problems.append(f"{ob.key:08x}+{rel:#x}: not a reference field")
            return None
        if mask != MUSIC:
            return None
        t = own.get(h) or base.get(h)
        if t is None:
            problems.append(f"{ob.key:08x}+{rel:#x}: {h:08x} not found")
        elif want is not None and t.cls != want:
            problems.append(f"{ob.key:08x}+{rel:#x}: {h:08x} is class {t.cls:#x}, not {want:#x}")
            return None
        return t

    lists = [o for o in pack.objs if o.cls == STATION_LIST]
    summary = []
    for L in lists:
        n = L.raw[5]
        for i in range(n):
            rec = get(L, 8 + 4 * i, STATION)
            if rec is None:
                continue
            tracks = 0
            for rel, flags in record_lists(rec):
                tl = get(rec, rel, TRACK_LIST)
                if tl is None:
                    continue
                get(tl, 0x08, CATEGORY)
                # +0x44 -> track array (0x02), or -1 and the tracks inline:
                # u16 count at +0x48, refs from +0x4c (t+0x12df30d)
                if 0x44 in tl.refs:
                    arr = get(tl, 0x44, TRACK_ARRAY)
                    fields = [(arr, 0x0C + 4 * j) for j in range(arr.u32(8))] if arr else []
                else:
                    fields = [(tl, 0x4C + 4 * j) for j in range(u16(tl.raw, 0x48))]
                tracks += sum(get(ob, rel, TRACK) is not None for ob, rel in fields)
            for rel in sorted(rec.refs):
                if rel < 0x3C:
                    get(rec, rel, None)
            summary.append(f"list {L.key:08x}: station {rec.u32(8):08x} flags {rec.raw[1]:#04x}, "
                           f"{rec.u32(0x3C)} track lists, {tracks} tracks")
    for ob in pack.objs:            # every pack ref resolves somewhere
        for rel, (h, mask) in ob.refs.items():
            if mask == MUSIC and h not in own and h not in base:
                problems.append(f"{ob.key:08x}+{rel:#x}: {h:08x} not found")
    return summary, sorted(set(problems))


def main():
    if len(sys.argv) > 3 and sys.argv[1] == "testpack":
        # testpack <core dir> <out.bin> [--copy <station id>] [--name <text>] [--slot N] [--entry-flags N]
        a = sys.argv
        opt = lambda k, d: a[a.index(k) + 1] if k in a else d
        core = core_music(a[2])
        pack = test_pack(core, int(opt("--copy", "f3992334"), 16), opt("--name", "SLOPCAST_TEST_01"),
                         int(opt("--slot", "16")),
                         int(opt("--entry-flags", "-1"), 0) if "--entry-flags" in a else None)
        out = write(pack)
        open(a[3], "wb").write(out)
        again = read(a[3])
        assert write(again) == out, "re-read of the pack does not match"
        summary, problems = verify(again, core)
        print(f"wrote {a[3]}: {len(out)} bytes, {len(again.objs)} objects, pool {len({t for o in again.objs for t in o.refs.values()})}")
        for s in summary:
            print(" ", s)
        print("  problems:", problems or "none")
        return
    if len(sys.argv) > 4 and sys.argv[1] == "slots":
        core = core_music(sys.argv[2])
        out = write(slots_pack(core, [int(x, 16) for x in sys.argv[4:]]))
        open(sys.argv[3], "wb").write(out)
        summary, problems = verify(read(sys.argv[3]), core)
        print(f"wrote {sys.argv[3]}: {len(out)} bytes, {len(summary)} stations; problems: {problems or 'none'}")
        return
    if len(sys.argv) > 2 and sys.argv[1] == "roundtrip":
        import glob
        for d in sys.argv[2:]:
            for f in sorted(glob.glob(os.path.join(d, "*.bin"))):
                print(roundtrip(f))
        return
    print(__doc__ or open(__file__).read().split("import")[0])


if __name__ == "__main__":
    main()
