# Read-only: everything the title keeps about each radio station, as a report (markdown) and JSON.
#
#   python radiofeatures.py [--pid N] [--base 0x...] [--out DIR] [--static-only]
#
# * Live (default): reads the running game with ReadProcessMemory only (gamemem.Game). Never writes.
#   --pid defaults to the process vodka.exe, --base to the last "the title is at" line of slopcast.log.
# * --static-only: no game needed; lists the radio natives found in VODKA's cached title image.
#
# What it reads (title build 0x6af783d4; see apps/slopcast/RADIO-FEATURES.md for the evidence):
#   owner [t+0xab5cdf8]: +8 name/logo array (ptr, u16 count, u16 cap), +0x40 station objects,
#   +0x840 object count, +0x964 visible count, +0x860/+0x868 global track-list unlock map.
#   station object: +0x360 record (audio metadata object, class 0x10), +0x3b8/+0x3c0 track-list
#   unlock map, and any object it points to that carries a text-id timeline (+0xbc count, +0xc0
#   array of {u32 start_ms, u32 text_id}).
#   text: a label hash's text through the title's loaded text blocks (MRU list t+0xab444a0,
#   blocks t+0xab44480, text-file pool t+0xab44380, each file a SwissTable of 0x110-byte groups).
import sys, os, re, json, struct, subprocess, argparse, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

BUILD = 0x6af783d4
DLL = os.path.expandvars(r"%APPDATA%/app.skuza.vodka/cache/images/larp-image-b99f876b74d4a77f.dll")
LOG = os.path.expandvars(r"%LOCALAPPDATA%/VODKA/mods/slopcast/slopcast.log")

# title RVAs (build 0x6af783d4)
OWNER_GLOBAL = 0xab5cdf8
OWNER_VTABLE = 0x61da110
TRACK_VTABLE = 0x61da120      # radio track class: slot 0x88 play position (double at +0x80), +0xb8 cap / +0xbc count / +0xc0 text-id timeline
TOLOWER = 0x65b23b0          # atStringHash's 256-byte fold table (A-Z -> a-z, '\' -> '/')
TXT_POOL = 0xab44380         # text-file pool: +8 id base, +0xc generation, +0x38 slots, +0x40 stride, +0x44 count, +0x60 in-use bitmap
TXT_BLOCKS = 0xab44480       # -> array of block pointers (block: +4 u32 file count, +8 -> {u32, u32 file id} x count)
TXT_MRU_N = 0xab4449c        # u32 count of loaded block handles
TXT_MRU = 0xab444a0          # -> u64 block handles (high 32 bits = block index)
DEFAULT_NAME_LABEL = 0xA4CB4487   # what native 0x677ff584ddfb6ef5 gives for a station with no entry
RANDOM_STATION = 0xEBE23568       # t+0x9c9040: this id picks a random visible station
SPECIAL_UNLOCK_STATION = 0x48548C26  # t+0x51c3bb0: its track lists keep their unlock bit in their own flags

# Radio natives (id -> (handler rva, what it does, how known)). "code" = read from the disassembly,
# "log" = seen in radio-args.log, "inferred" = from shape and context only.
RADIO_NATIVES = {
    0x383462bd52ad0e50: (0x4bf40d0, "current station id of the given radio context", "log"),
    0x334fa1e99a0a0520: (0x4bf73e0, "station-changed event (arg2 -> {+8 kind, +0xc station})", "log"),
    0xfb9357464d7135ea: (0x4bf4a40, "station id at menu index i; past the end: label hash of \"OFF\"", "code"),
    0x677ff584ddfb6ef5: (0x4bf49f0, "station info by id: {id, name label, u64 logo key, u32}; missing -> name label 0xA4CB4487", "code"),
    0xaf1fe2180e9df134: (0x4bf4630, "visible station count (owner+0x964)", "code"),
    0x2698153dbc2b0b9a: (0x4bf3a10, "current track TITLE label of an entity's radio: atStringHash(\"<text id>S\")", "code+log"),
    0x4561e0ba4d1ce9ca: (0x4bf39b0, "current track ARTIST label of an entity's radio: atStringHash(\"<text id>A\")", "code+log"),
    0xf1fd815062f68265: (0x4bf66f0, "is track list <hash> held back on station <id>", "code+log"),
    0x22d9b7eec3d13712: (0x4bf6d70, "hold back track list <hash> on station <id> (sets bit 0)", "code"),
    0x244be52884a66c63: (0x4bfa7d0, "release track list <hash> on station <id> (state 01 -> 00, undone at manager reset)", "code"),
    0xdb74d23e4e9a5483: (0x4bfa780, "switch news bulletin <track hash> on (story bulletins join the play-first ring)", "code"),
    0xb678156c2721af31: (0x4bf6d20, "switch news bulletin <track hash> off (and drop it from the ring)", "code"),
    0x2383ce86e9d52467: (0x37589b0, "label string object from (hint, label hash): what UI text is made from", "code (VODKA shopnames.rs)"),
    0x36d40bf6d8ea1b16: (0x3e85a60, "GET_HASH_KEY (atStringHash of a script string)", "code"),
}


def joaat(s, fold=None):
    h = 0
    for c in s.encode("utf-8"):
        if fold: c = fold[c]
        h = (h + c) & 0xffffffff; h = (h + (h << 10)) & 0xffffffff; h ^= h >> 6
    h = (h + (h << 3)) & 0xffffffff; h ^= h >> 11; h = (h + (h << 15)) & 0xffffffff
    return h


def default_fold():
    f = list(range(256))
    for c in range(ord('A'), ord('Z') + 1): f[c] = c + 32
    f[ord('\\')] = ord('/')
    return bytes(f)


def track_labels(text_id, fold):
    """The title and artist label hashes the title makes for a track text id (t+0x4c0bc70 / t+0x4c0bda0)."""
    return joaat(f"{text_id}S", fold), joaat(f"{text_id}A", fold)


# ---------------------------------------------------------------- static: natives from the image file

def load_image(path=DLL):
    f = open(path, "rb").read()
    pe = struct.unpack_from('<I', f, 0x3c)[0]
    ns = struct.unpack_from('<H', f, pe + 6)[0]; op = struct.unpack_from('<H', f, pe + 20)[0]
    stamp = struct.unpack_from('<I', f, pe + 8)[0]
    size = struct.unpack_from('<I', f, pe + 24 + 56)[0]
    img = bytearray(size); code = []
    for i in range(ns):
        s = pe + 24 + op + i * 40
        vs, va, rs, rp = struct.unpack_from('<IIII', f, s + 8); ch = struct.unpack_from('<I', f, s + 36)[0]
        n = min(rs, vs or rs, size - va); img[va:va + n] = f[rp:rp + n]
        if ch & 0x20000000: code.append((va, va + vs))
    return bytes(img), code, stamp


def scan_natives(img, code):
    """Every native handler by id: it starts after int3 padding with `cmp dword [rcx+10h],0; js probe`,
    and the probe stores the handler's own id with `mov r64, imm64` (as crates/modsig does)."""
    out = {}
    for s, e in code:
        for m in re.finditer(rb'\x83\x79\x10\x00', img[s:e]):
            a = s + m.start(); st = a
            while st > a - 0x30 and img[st - 1] != 0xcc: st -= 1
            if img[st - 1] != 0xcc: continue
            w = img[a + 4:a + 16]; tgt = None
            for k in range(5):
                if w[k] == 0x78: tgt = a + 4 + k + 2 + struct.unpack('b', w[k + 1:k + 2])[0]; break
                if w[k] == 0x0f and w[k + 1] == 0x88: tgt = a + 4 + k + 6 + struct.unpack('<i', w[k + 2:k + 6])[0]; break
            if tgt is None: continue
            mm = re.search(rb'[\x48\x49][\xb8-\xbf](.{8})', img[tgt:tgt + 24], re.S)
            if mm: out[struct.unpack('<Q', mm.group(1))[0]] = st
    return out


def static_report():
    img, code, stamp = load_image()
    nat = scan_natives(img, code)
    by_rva = sorted((r, i) for i, r in nat.items())
    radio = [(r, i) for r, i in by_rva if 0x4bf0000 <= r < 0x4bfb000]
    lines = [f"# Radio natives in the title image (stamp {stamp:#x}{'' if stamp == BUILD else ' - NOT the documented build'})", "",
             f"{len(nat)} native handlers found; {len(radio)} in the radio block t+0x4bf0000..0x4bfb000.", "",
             "| id | handler | meaning | how known |", "|---|---|---|---|"]
    for i, (rva, what, how) in RADIO_NATIVES.items():
        found = nat.get(i)
        lines.append(f"| `{i:#018x}` | t+{found or 0:#x}{'' if found == rva else ' (documented t+%#x)' % rva} | {what} | {how} |")
    rest = [f"`{i:016x}` t+{r:#x}" for r, i in radio if i not in RADIO_NATIVES]
    lines += ["", f"Not mapped yet ({len(rest)}): " + ", ".join(rest)]
    return "\n".join(lines) + "\n", {"stamp": stamp, "natives": {f"{i:016x}": f"{r:x}" for r, i in by_rva},
                                     "radio_block": [f"{i:016x}" for r, i in radio]}


# ---------------------------------------------------------------- live

def find_pid():
    out = subprocess.run(["tasklist", "/FI", "IMAGENAME eq vodka.exe", "/FO", "CSV", "/NH"], capture_output=True, text=True).stdout
    m = re.search(r'"vodka\.exe","(\d+)"', out, re.I)
    return int(m.group(1)) if m else None


def find_base():
    base = None
    try:
        for line in open(LOG, encoding="utf-8", errors="replace"):
            m = re.search(r"the title is at (0x[0-9a-f]+)", line)
            if m: base = int(m.group(1), 16)
    except OSError:
        pass
    return base


class Reader:
    def __init__(self, g):
        self.g = g; self.b = g.base
    def u8(self, a):
        x = self.g.rd(a, 1); return x[0] if x else None
    def u16(self, a):
        x = self.g.rd(a, 2); return struct.unpack('<H', x)[0] if x else None
    def u32(self, a): return self.g.u32(a) if a else None
    def u64(self, a): return self.g.u64(a) if a else None
    def f32(self, a):
        x = self.g.rd(a, 4); return struct.unpack('<f', x)[0] if x else None
    def rd(self, a, n): return self.g.rd(a, n) if a else None
    def cstr(self, a, cap=256):
        if not a: return None
        out = b""
        while len(out) < cap:
            chunk = min(64, 0x1000 - ((a + len(out)) & 0xfff))
            b = self.g.rd(a + len(out), chunk) or self.g.rd(a + len(out), min(chunk, 8)) or self.g.rd(a + len(out), 1)
            if not b: break
            i = b.find(b"\0")
            if i >= 0: return out + b[:i]
            out += b
        return out if out else None
    def in_image(self, v): return v is not None and self.b <= v < self.b + 0x10000000
    def heapish(self, v): return v is not None and v % 8 == 0 and 0x10000 <= v < 0x7fff_ffff_0000 and not self.in_image(v)


def printable(b):
    if not b: return False
    try: s = b.decode("utf-8")
    except UnicodeDecodeError: return False
    return all(c.isprintable() or c in "\n\t" for c in s)


class Text:
    """Read-only copy of the title's label lookup: t+0x37580d0 -> t+0x3758400 -> t+0x4ffe10."""
    def __init__(self, r):
        self.r = r; b = r.b
        self.id_base = r.u32(b + TXT_POOL + 8); self.gen = r.u32(b + TXT_POOL + 0xc)
        self.slots = r.u64(b + TXT_POOL + 0x38); self.stride = r.u32(b + TXT_POOL + 0x40)
        self.count = r.u32(b + TXT_POOL + 0x44); self.bitmap = r.u64(b + TXT_POOL + 0x60)
        self.blocks = r.u64(b + TXT_BLOCKS)
        n = r.u32(b + TXT_MRU_N) or 0; mru = r.u64(b + TXT_MRU)
        self.handles = [r.u64(mru + i * 8) for i in range(min(n, 4096))] if mru else []
        self.files = []  # table headers, newest block first, each block's files newest first (as the title searches)
        for h in reversed(self.handles):
            if h is None: continue
            blk = r.u64(self.blocks + (h >> 32) * 8) if self.blocks else None
            if not blk: continue
            fc = r.u32(blk + 4) or 0; fl = r.u64(blk + 8)
            for i in reversed(range(min(fc, 4096))):
                fid = r.u32(fl + i * 8 + 4) if fl else None
                if fid is None: continue
                hdr = self.table_of(fid)
                if hdr and hdr not in self.files: self.files.append(hdr)
        self.cache = {}
    def ok(self):
        return bool(self.files)
    def table_of(self, file_id):
        r = self.r
        if (~file_id & 0x0FFFFFFF) == 0: file_id = 0x0FFFFFFF
        handle = (((self.gen or 0) & 0x3f) << 22) | ((file_id - (self.id_base or 0)) & 0x3FFFFF)
        idx = handle & 0x3FFFFF
        if idx == 0x3FFFFF or self.count is None or idx >= self.count or not self.slots or not self.bitmap: return None
        bits = r.u8(self.bitmap + (idx >> 3))
        if bits is None or not (bits >> (idx & 7)) & 1: return None
        slot = self.slots + idx * self.stride
        p = r.u64(slot)
        return r.u64(p) if p else None
    def find_value(self, hdr, h):
        r = self.r
        n = r.u32(hdr); groups = r.u64(hdr + 8)
        if not n or not groups or n & (n - 1): return None
        mask = n - 1; gi = (h >> 7) & mask; h2 = h & 0x7f
        for _ in range(n):
            g = r.rd(groups + gi * 0x110, 0x110)
            if not g: return None
            for i in range(16):
                if g[i] == h2 and struct.unpack_from('<I', g, 0x10 + i * 16)[0] == h:
                    return struct.unpack_from('<Q', g, 0x18 + i * 16)[0]
            if any(c & 0x80 for c in g[:16]): return None
            gi = (gi + 1) & mask
        return None
    def entry_text(self, v):
        """The text of a text-file value. The value is an object the title asks through its vtable (+8);
        its layout is not decoded yet, so this looks for the string: the value itself, or a pointer in
        its first 0x40 bytes. Returns (text, how)."""
        r = self.r
        s = r.cstr(v, 512)
        if s and printable(s) and not r.in_image(r.u64(v)): return s.decode("utf-8"), "value is the string"
        for off in range(0, 0x40, 8):
            p = r.u64(v + off)
            if p and not r.in_image(p) and 0x10000 <= p < 0x7fff_ffff_0000:
                s = r.cstr(p, 512)
                if s and len(s) >= 1 and printable(s): return s.decode("utf-8"), f"string at value+{off:#x}"
        # inline after a vtable
        if r.in_image(r.u64(v)):
            for off in (8, 0x10, 0x18, 0x20):
                s = r.cstr(v + off, 512)
                if s and len(s) >= 2 and printable(s): return s.decode("utf-8"), f"inline at value+{off:#x}"
        return None, "value found, text not decoded (vtable %s)" % (hex(r.u64(v) - r.b) if r.in_image(r.u64(v)) else "?")
    def lookup(self, h):
        if not h: return None
        if h in self.cache: return self.cache[h]
        res = None
        for hdr in self.files:
            v = self.find_value(hdr, h)
            if v:
                t, how = self.entry_text(v)
                res = {"label": f"{h:08x}", "text": t, "how": how, "value": hex(v)}
                break
        self.cache[h] = res
        return res


def decode_record(r, rec, n=0x80):
    b = r.rd(rec, n) or b""
    if len(b) < 0x40: return {"error": "unreadable"}
    flags = struct.unpack_from('<I', b, 1)[0]
    words = {f"+{o:#04x}": f"{struct.unpack_from('<I', b, o)[0]:08x}" for o in range(4, len(b) - 3, 4)}
    refs = {k: v for k, v in words.items() if 0x00100000 <= int(v, 16) < 0x01000000}
    return {
        "class": b[0], "flags": f"{flags:08x}", "flag_byte": b[1],
        "flag_bits": {"0x04 locked": bool(b[1] & 4), "0x10 hidden": bool(b[1] & 0x10), "0x01": bool(b[1] & 1), "0x02": bool(b[1] & 2)},
        "tristates_hi": [(flags >> (2 * i)) & 3 for i in range(8, 16)],
        "id": f"{struct.unpack_from('<I', b, 8)[0]:08x}",
        "f10": struct.unpack_from('<f', b, 0x10)[0],
        "u20": f"{struct.unpack_from('<I', b, 0x20)[0]:08x}",
        "u38": f"{struct.unpack_from('<I', b, 0x38)[0]:08x}",
        "metadata_refs": refs, "words": words, "hex": b.hex(),
    }


def timeline_at(r, obj):
    """{start_ms, text_id} pairs if obj+0xbc/+0xc0 look like a text-id timeline (t+0xfbbea0)."""
    cnt = r.u32(obj + 0xbc); arr = r.u64(obj + 0xc0)
    if cnt is None or not 0 < cnt <= 256 or not r.heapish(arr): return None
    b = r.rd(arr, cnt * 8)
    if not b: return None
    pairs = [struct.unpack_from('<II', b, i * 8) for i in range(cnt)]
    if any(pairs[i][0] > pairs[i + 1][0] for i in range(cnt - 1)): return None
    if any(t > 10_000_000 for _, t in pairs): return None
    return pairs


def unlock_map(r, buckets, nb):
    """t+0x1cba40: buckets of nodes {u32 key, pad, u64 value, u64 next}; value: {+4 n, +8 -> 16-byte entries, +0x10 bitset, +0x20 enabled}."""
    out = []
    if not r.heapish(buckets) or not nb or nb > 4096: return out
    for i in range(nb):
        node = r.u64(buckets + i * 8); guard = 0
        while node and r.heapish(node) and guard < 64:
            key = r.u32(node); val = r.u64(node + 8)
            item = {"tracklist": f"{key:08x}", "value": hex(val) if val else None}
            if val and r.heapish(val):
                n = r.u32(val + 4) or 0; ents = r.u64(val + 8); on = r.u8(val + 0x20)
                lst = []
                for k in range(min(n, 256)):
                    ek = r.u64(ents + k * 16) if ents else None
                    word = r.u32(val + 0x10 + (k >> 5) * 4)
                    lst.append({"key": f"{ek:x}" if ek is not None else None, "unlocked": bool(word is not None and (word >> (k & 31)) & 1)})
                item.update({"enabled": on, "entries": lst})
            out.append(item)
            node = r.u64(node + 0x10); guard += 1
    return out


def live_report(pid, base, fold_from_game=True):
    from gamemem import Game
    g = Game(pid, base); r = Reader(g)
    if r.rd(base, 2) != b"MZ": raise SystemExit(f"no image at {base:#x}")
    pe = r.u32(base + 0x3c); stamp = r.u32(base + pe + 8)
    fold = r.rd(base + TOLOWER, 256) if fold_from_game else None
    if not fold or fold[ord('A')] != ord('a'): fold = default_fold()
    owner = r.u64(base + OWNER_GLOBAL)
    vt = r.u64(owner) if owner else None
    rep = {"pid": pid, "base": hex(base), "stamp": hex(stamp or 0), "build_ok": stamp == BUILD,
           "owner": hex(owner or 0), "owner_vtable": hex(vt - base) if vt and r.in_image(vt) else None,
           "time": time.strftime("%Y-%m-%d %H:%M:%S")}
    if not owner: rep["error"] = "no radio owner yet (load story mode first)"; return rep
    text = Text(r)
    rep["text"] = {"blocks_loaded": len(text.handles), "text_files": len(text.files), "pool_files": text.count}
    arr = r.u64(owner + 8); cc = r.u32(owner + 0x10) or 0
    entries = {}
    for i in range(min(cc & 0xffff, 512)):
        e = r.rd(arr + i * 0x18, 0x18)
        if not e: break
        sid, lab, key, x = struct.unpack_from('<IIQI', e)
        entries[sid] = {"index": i, "name_label": f"{lab:08x}", "logo_key": f"{key:016x}", "extra": f"{x:08x}"}
    rep["name_logo_array"] = {"ptr": hex(arr or 0), "count": cc & 0xffff, "capacity": cc >> 16}
    n = r.u32(owner + 0x840) or 0; vis = r.u32(owner + 0x964)
    rep["objects"] = n; rep["visible"] = vis
    try:
        rep["global_unlocks"] = unlock_map(r, r.u64(owner + 0x860), r.u32(owner + 0x868))
    except Exception as ex:
        rep["global_unlocks"] = []; rep["global_unlocks_error"] = repr(ex)
    rep["default_name"] = text.lookup(DEFAULT_NAME_LABEL)
    rep["off_label"] = text.lookup(joaat("OFF", fold))
    stations = []
    for i in range(min(n, 512)):
        obj = r.u64(owner + 0x40 + i * 8)
        if not obj: continue
        rec = r.u64(obj + 0x360)
        st = {"index": i, "object": hex(obj), "object_vtable": hex(r.u64(obj) - base) if r.in_image(r.u64(obj)) else None,
              "record": hex(rec or 0), "obj_380": hex(r.u64(obj + 0x380) or 0)}
        d = decode_record(r, rec) if rec else {"error": "no record"}
        st["record_fields"] = d
        sid = int(d["id"], 16) if "id" in d else None
        fb = d.get("flag_byte", 0) or 0
        st["id"] = d.get("id")
        st["visible_rule"] = (fb & 0x0c) != 0x04 and (fb & 0x30) != 0x10
        st["in_menu"] = i < (vis or 0)
        ent = entries.get(sid)
        st["entry"] = ent
        name_label = int(ent["name_label"], 16) if ent else DEFAULT_NAME_LABEL
        st["name"] = text.lookup(name_label)
        st["name_from_id"] = text.lookup(sid) if sid and (not ent or name_label != sid) else None
        try:
            st["unlocks"] = unlock_map(r, r.u64(obj + 0x3b8), r.u32(obj + 0x3c0))
        except Exception as ex:  # a layout guess that does not hold must not stop the report
            st["unlocks"] = []; st["unlocks_error"] = repr(ex)
        # text-id timelines: the object itself, then objects it points to (first 0x700 bytes)
        tls = []
        t0 = timeline_at(r, obj)
        if t0: tls.append(("object", t0))
        body = r.rd(obj, 0x700) or b""
        for off in range(0, len(body), 8):
            p = struct.unpack_from('<Q', body, off)[0]
            if off == 0x360 or not r.heapish(p): continue
            t = timeline_at(r, p)
            if t:
                vt = r.u64(p)
                tag = " (track class t+0x61da120)" if vt == base + TRACK_VTABLE else (f" (vtable t+{vt - base:#x})" if r.in_image(vt) else "")
                tls.append((f"[object+{off:#x}] {p:#x}{tag}", t))
        st["timelines"] = []
        for where, pairs in tls[:4]:
            rows = []
            for ms, tid in pairs:
                row = {"start_ms": ms, "text_id": tid}
                if tid > 1:
                    s, a = track_labels(tid, fold)
                    row.update({"title_label": f"{s:08x}", "artist_label": f"{a:08x}", "title": (text.lookup(s) or {}).get("text"), "artist": (text.lookup(a) or {}).get("text")})
                rows.append(row)
            st["timelines"].append({"where": where, "entries": rows})
        stations.append(st)
    rep["stations"] = stations
    # track objects the owner points at directly (first 0x1000 bytes, past the station list)
    owner_tracks = []
    body = r.rd(owner, 0x1000) or b""
    for off in range(0x840, len(body), 8):
        p = struct.unpack_from('<Q', body, off)[0]
        if r.heapish(p) and r.u64(p) == base + TRACK_VTABLE:
            owner_tracks.append({"at": f"owner+{off:#x}", "track": hex(p), "timeline": timeline_at(r, p)})
    rep["owner_tracks"] = owner_tracks
    return rep


def md(rep, static_md):
    L = ["# Radio features report", ""]
    if "stations" not in rep:
        L += ["No live read: " + rep.get("error", "game not running"), "", static_md]
        return "\n".join(L)
    L += [f"Read {rep['time']} from pid {rep['pid']}, title at {rep['base']} (stamp {rep['stamp']}, {'documented build' if rep['build_ok'] else 'OTHER BUILD: offsets may be wrong'}).", "",
          f"Owner {rep['owner']} (vtable t+{rep['owner_vtable']}), {rep['objects']} station objects, {rep['visible']} visible. "
          f"Name/logo array {rep['name_logo_array']['count']}/{rep['name_logo_array']['capacity']} entries. "
          f"Text: {rep['text']['blocks_loaded']} blocks, {rep['text']['text_files']} files searched.", "",
          f"Default name label 0xA4CB4487 -> {json.dumps((rep['default_name'] or {}).get('text'))}; \"OFF\" -> {json.dumps((rep['off_label'] or {}).get('text'))}", "",
          "| # | id | flags | menu | name label | name text | logo key | rec +0x10 | rec +0x20 | rec +0x38 | metadata refs | unlock lists | timeline |",
          "|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for s in rep["stations"]:
        d = s["record_fields"]; e = s["entry"] or {}
        nm = (s["name"] or {}).get("text") or ""
        if not nm and s.get("name_from_id"): nm = "(id) " + (s["name_from_id"].get("text") or "")
        tl = sum(len(t["entries"]) for t in s["timelines"])
        L.append(f"| {s['index']} | {s['id']} | {d.get('flag_byte', 0):#04x} | {'yes' if s['in_menu'] else ''} | {e.get('name_label', '-')} | {nm.replace('|', '/')} | "
                 f"{e.get('logo_key', '-')} | {d.get('f10', 0):.3g} | {d.get('u20', '')} | {d.get('u38', '')} | {len(d.get('metadata_refs', {}))} | {len(s['unlocks'])} | {tl} |")
    L += ["", "## Timelines (current track text ids) and unlockable track lists", ""]
    for s in rep["stations"]:
        if not s["timelines"] and not s["unlocks"]: continue
        L.append(f"### {s['id']} {((s['name'] or {}).get('text') or '')}")
        for t in s["timelines"]:
            L.append(f"- timeline at {t['where']}:")
            for row in t["entries"]:
                L.append(f"  - {row['start_ms']} ms: text id {row['text_id']}" + (f" -> \"{row.get('title')}\" / \"{row.get('artist')}\" (labels {row.get('title_label')} {row.get('artist_label')})" if row['text_id'] > 1 else " (no text)"))
        for u in s["unlocks"]:
            on = sum(1 for x in u.get("entries", []) if x["unlocked"])
            L.append(f"- track list {u['tracklist']}: {on}/{len(u.get('entries', []))} unlocked, enabled {u.get('enabled')}")
        L.append("")
    L += ["## Records (raw)", "", "Record = audio metadata object (class byte, u32 tristate flags at +1, id at +8). Words shown from +4.", ""]
    for s in rep["stations"]:
        d = s["record_fields"]
        if "words" not in d: continue
        L.append(f"- {s['index']:3} {s['id']} class {d['class']:#x} flags {d['flags']}: " + " ".join(f"{k}={v}" for k, v in d["words"].items()))
    L += ["", static_md]
    return "\n".join(L)


def main():
    ap = argparse.ArgumentParser(description="Read-only radio station report (live game, or --static-only).")
    ap.add_argument("--pid", type=int); ap.add_argument("--base", type=lambda s: int(s, 16))
    ap.add_argument("--out", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "out"))
    ap.add_argument("--static-only", action="store_true")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    static_md, static_js = static_report()
    rep = {"error": "static only"}
    if not a.static_only:
        pid = a.pid or find_pid(); base = a.base or find_base()
        if not pid: rep = {"error": "vodka.exe is not running"}
        elif not base: rep = {"error": "no 'the title is at' line in slopcast.log; pass --base"}
        else: rep = live_report(pid, base)
    rep["static"] = static_js
    open(os.path.join(a.out, "radio-features.json"), "w", encoding="utf-8").write(json.dumps(rep, indent=1, ensure_ascii=False))
    open(os.path.join(a.out, "radio-features.md"), "w", encoding="utf-8").write(md(rep, static_md))
    print(f"{'live' if 'stations' in rep else 'static'} report: {os.path.join(a.out, 'radio-features.md')} (+ .json)")
    if "stations" in rep:
        named = sum(1 for s in rep["stations"] if (s["name"] or {}).get("text"))
        print(f"{len(rep['stations'])} stations, {named} with name text, text files searched: {rep['text']['text_files']}")


if __name__ == "__main__":
    main()
