# Read-only: the title's radio audio path, from a station's track to the Opus decode stream.
#
#   python audiopath.py --static            # no game: check the hook sites and tables in the cached image
#   python audiopath.py                     # live snapshot: stations/tracks/sounds, Opus streams, decoders, owners
#   python audiopath.py --watch 30          # live: every second, which Opus streams/decoders appear or go
#   python audiopath.py --owners 3          # live: follow pointers to each decoder up to 3 levels (slow: full scans)
#   python audiopath.py --station 1f512c01  # only this station in the station part
#   python audiopath.py --chain             # fast: each station's track -> sound -> pcm source -> Opus decoder/stream
#
# --pid defaults to vodka.exe, --base to the last "the title is at" line of slopcast.log.
# Writes out/audio-path.json (git-ignored) and prints a summary. Never writes to the game.
# All offsets are for title build 0x6af783d4; see RADIO-FEATURES.md, "In-engine audio path".
import sys, os, re, json, time, struct, argparse
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from radiofeatures import find_pid, find_base, load_image, BUILD, OWNER_GLOBAL

# --- the Opus decode path (xapu.dll, decoded by VODKA's larp-hle apu.rs) ---
APU_HANDLE = 0x9ae8960       # XApuConnect handle (u64); the per-stream table lives after it
APU_STREAMS = 0x9ae8960 + 0x330   # 256 x {u32 state, u32 output bytes, i32 buffer slot}
APU_FREE_HEAD = 0x9ae8968    # u16 first free stream id (0x100 = none); free list words at +0xa
APU_CONNECT_IN = 0x9ae9890   # ConnectInput {process, streams, commands_per_stream, memory, frames_per_output, options}
APU_MEMORY = 0x9ae98a8       # ConnectOutput.memory: inputs at slot*0x280, float outputs at 0x14000 + slot*0x1e00
DECODERS_LIVE = 0x9ae8930    # u32, lock inc'd per decoder made by the factory t+0x4ee95f0
STREAM_DECODERS = 0x9aea530  # u32, decoders made for stream channels (t+0x78560); limit u32 at [t+0xa9240a8]
STREAM_DECODER_MAX = 0xa9240a8
PACKET_QUEUES = (0x9ae8c70, 0x9ae8c80)   # {u32 cap, u32 count, ptr} of 0x28-byte packet jobs

VT_OPUS = 0x65f4730          # decoder class for format 0xb (0x5b60 bytes)
VT_XMA = 0x65f4fc0           # decoder class for format 5 (0x2028 bytes, AcpHal XMA contexts)
VT_PCM = 0x65f4f30           # decoder class for formats 0..3 (0x570 bytes)
VT_TRACK = 0x61da120         # radio track class
# Per-stream state, as t+0x4eaa840 (dequeue loop) and t+0x4eaa940 (set state) use it. 1 and 4/5 are
# certain from the code; 2/3/6 are guesses. 0 = never used (the table starts zeroed).
STATE_NAMES = {0: "unused", 1: "activating", 2: "deactivating", 3: "3?", 4: "ready/in flight", 5: "result ready", 6: "6?"}

# --- sounds (track +0x340 / +0x348 are sound handles) ---
SOUND_POOL = 0xab73aa0       # [t+..] -> pool; bucket stride 0x8ad0; objects [pool+b*0x8ad0+0x8ab8] + idx*[t+0xab73a88]
SOUND_STRIDE = 0xab73a88

# --- audio timers (track position = timer - start(+0x80) + offset(+0x88)) ---
AUDIO_ENGINE = 0xa924088     # [t+..] + 0x1660 = timer manager; timer i: +0x3030 + i*0x468 (double), valid byte +0x3490

# --- sound -> decoder (confirmed live 2026-12-16, pid 11448) ---
# track +0x340 sound (vtable t+0x65f9580) --u16 child indices at +0xb4.. (0xffff ends), same pool bucket-->
#   t+0x65f9010 sound --children--> t+0x65f7e20 channel sounds: u16 +0x21c = pcm source id, u16 +0x21e = channel
#   pcm source = [t+0x9af29f8] + id * u32[t+0x9af2a04] (count u32[t+0x9af2a00]); +0x60 = decoder
PCM_POOL = 0x9af29f8
VT_STREAM_SOUND, VT_MID_SOUND, VT_CHANNEL_SOUND = 0x65f9580, 0x65f9010, 0x65f7e20

MEDIA_VOLUME = 0x9f15e98     # the Media slider, int 0..10 (RADIO.md)
MEDIA_SMOOTH = 0x759487c     # float 0..1 moving toward it

# Hook sites proposed in RADIO-FEATURES.md, with their modsig-style signatures.
SITES = [
    ("opus_take_output", 0x4e64b10,
     "55 56 57 48 89 E5 48 89 CE 8B 89 58 5B 00 00 48 8D 15 ?? ?? ?? ?? 48 63 C1 48 8D 04 40 44 8B 8C 82 38 03 00 00"),
    ("opus_decoder_init", 0x4ee9920,
     "56 57 48 83 EC 68 44 89 C6 48 89 CF E8 ?? ?? ?? ?? 84 C0 74 ?? E8 ?? ?? ?? ?? 89 87 58 5B 00 00"),
]
IAT = {"XApuConnect": 0x6794140, "XApuDequeueResult": 0x6794148, "XApuDisconnect": 0x6794150,
       "XApuEnqueueCommand": 0x6794158, "XApuGetResultCount": 0x6794160}


def sig_hits(text, va, sig):
    rx = b"".join(b"." if t == "??" else re.escape(bytes([int(t, 16)])) for t in sig.split())
    return [m.start() + va for m in re.finditer(rx, text, re.S)]


def static_report():
    img, code, stamp = load_image()
    out = {"stamp": hex(stamp), "build_ok": stamp == BUILD, "sites": [], "vtables": {}}
    va, end = code[0]
    text = img[va:end]
    for name, rva, sig in SITES:
        hits = sig_hits(text, va, sig)
        out["sites"].append({"name": name, "rva": hex(rva), "first_bytes": img[rva:rva + 16].hex(" "),
                             "signature": sig, "hits": [hex(h) for h in hits], "unique_here": hits == [rva]})
    for name, vt in (("opus", VT_OPUS), ("xma", VT_XMA), ("pcm", VT_PCM)):
        slots = [struct.unpack_from("<Q", img, vt + 8 * i)[0] - 0x140000000 for i in range(26)]
        out["vtables"][name] = {"rva": hex(vt), "slots": [hex(s) for s in slots]}
    out["iat"] = {k: hex(v) for k, v in IAT.items()}
    return out


class Mem:
    def __init__(self, pid, base):
        from gamemem import Game
        self.g = Game(pid, base); self.b = base
    def rd(self, a, n): return self.g.rd(a, n) if a else None
    def u8(self, a):
        x = self.rd(a, 1); return x[0] if x else None
    def u16(self, a):
        x = self.rd(a, 2); return struct.unpack("<H", x)[0] if x else None
    def u32(self, a):
        x = self.rd(a, 4); return struct.unpack("<I", x)[0] if x else None
    def i32(self, a):
        x = self.rd(a, 4); return struct.unpack("<i", x)[0] if x else None
    def u64(self, a):
        x = self.rd(a, 8); return struct.unpack("<Q", x)[0] if x else None
    def f64(self, a):
        x = self.rd(a, 8); return struct.unpack("<d", x)[0] if x else None
    def f32(self, a):
        x = self.rd(a, 4); return struct.unpack("<f", x)[0] if x else None
    def rva(self, v):
        return v - self.b if v and self.b <= v < self.b + 0x10000000 else None

    def scan(self, targets, step=8, most_hits=4000):
        """Every aligned qword in private RW memory equal to one of targets -> [(address, value)]."""
        if not targets: return []
        pats = sorted({struct.pack("<Q", t) for t in targets})
        rx = re.compile(b"|".join(re.escape(p) for p in pats))
        hits = []
        for base, size in self.g.regions():
            off = 0
            while off < size:
                n = min(32 << 20, size - off)
                buf = self.rd(base + off, n)
                if buf:
                    for m in rx.finditer(buf):
                        a = base + off + m.start()
                        if a % step == 0:
                            hits.append((a, struct.unpack("<Q", m.group(0))[0]))
                            if len(hits) >= most_hits: return hits
                off += n
        return hits


def apu_state(m):
    b = m.b
    cin = m.rd(b + APU_CONNECT_IN, 24)
    st = {"handle": hex(m.u64(b + APU_HANDLE) or 0),
          "connect_input": dict(zip(["process", "streams", "commands_per_stream", "memory", "frames_per_output", "options"],
                                    struct.unpack("<6I", cin))) if cin else None,
          "memory": hex(m.u64(b + APU_MEMORY) or 0),
          "free_head": m.u16(b + APU_FREE_HEAD),
          "decoders_made_live": m.u32(b + DECODERS_LIVE),
          "stream_channel_decoders": m.u32(b + STREAM_DECODERS),
          "stream_channel_decoder_limit": m.u32(b + STREAM_DECODER_MAX),
          "packet_queues": [dict(zip(["cap", "count"], struct.unpack("<II", m.rd(b + q, 8) or b"\0" * 8))) for q in PACKET_QUEUES],
          "streams": {}}
    raw = m.rd(b + APU_STREAMS, 256 * 12)
    if raw:
        for i in range(256):
            s, nbytes, slot = struct.unpack_from("<IIi", raw, i * 12)
            if s:
                st["streams"][i] = {"state": s, "state_name": STATE_NAMES.get(s, str(s)), "output_bytes": nbytes, "slot": slot}
    return st


def decoder_fields(m, d, kind):
    out = {"addr": hex(d), "kind": kind}
    if kind != "opus":
        out["head"] = (m.rd(d, 0x80) or b"").hex()
        return out
    out.update({"format": m.u32(d + 8), "x0c": m.u32(d + 0xc), "xd0": m.u32(d + 0xd0), "xd4_bytes_per_packet?": m.u32(d + 0xd4),
                "xd8": m.u32(d + 0xd8), "rate": m.u32(d + 0xdc), "channels": m.u8(d + 0xe0), "block": m.i32(d + 0xf4),
                "stream": m.i32(d + 0x5b58)})
    blocks = []
    for i in range(2):
        blk = d + 0x10 + i * 0x60
        blocks.append({"read_ptr": hex(m.u64(blk + 0x10) or 0), "state": m.u32(blk + 0x20),
                       "skip": m.u32(blk + 0x40), "x48": m.u32(blk + 0x48), "packets": m.u32(blk + 0x4c), "of": m.u32(blk + 0x50)})
    out["blocks"] = blocks
    out["ring_100"] = (m.rd(d + 0x100, 0x60) or b"").hex()
    return out


def find_decoders(m):
    vts = {m.b + VT_OPUS: "opus", m.b + VT_XMA: "xma", m.b + VT_PCM: "pcm"}
    hits = m.scan(list(vts), step=16)
    return [(a, vts[v]) for a, v in hits]


def resolve_sound(m, handle_addr):
    h = m.rd(handle_addr, 8)
    if not h: return None
    gen, idx, b6 = struct.unpack_from("<IHB", h)
    bucket = b6 & 0xF; idx &= 0x7FF
    if bucket == 0xF or idx == 0x7FF or gen == 0: return None
    pool = m.u64(m.b + SOUND_POOL)
    if not pool: return None
    check = pool + bucket * 0x8AD0 + (0x7608 if b6 & 0x10 else 0x6208) + idx * 4
    if m.u32(check) != gen: return {"handle": h.hex(), "stale": True}
    stride = m.u32(m.b + SOUND_STRIDE) or 0
    sound = (m.u64(pool + bucket * 0x8AD0 + 0x8AB8) or 0) + idx * stride
    vt = m.u64(sound)
    return {"handle": h.hex(), "sound": hex(sound), "vtable": hex(m.rva(vt)) if m.rva(vt) else None,
            "state_fe": (m.u8(sound + 0xFE) or 0) & 3, "time_170": m.f64(sound + 0x170),
            "head": (m.rd(sound, 0x200) or b"").hex()}


def timers(m):
    eng = m.u64(m.b + AUDIO_ENGINE)
    if not eng: return {}
    mgr = eng + 0x1660; out = {}
    for i in range(0xCD):
        if m.u8(mgr + i * 0x468 + 0x3490):
            out[i] = m.f64(mgr + i * 0x468 + 0x3030)
    return out


def children(m, sound):
    out = []
    for o in range(0xb4, 0xd0, 2):
        v = m.u16(sound + o)
        if v is None or v == 0xffff: break
        out.append(v)
    return out


def sound_decoders(m, handle_addr):
    """The decoders behind a track's sound handle: [{channel, pcm_source, decoder, stream, channels, state, bytes, slot}]."""
    h = m.rd(handle_addr, 8)
    s = resolve_sound(m, handle_addr)
    if not h or not s or not s.get("sound"): return []
    sound = int(s["sound"], 16); bucket = h[6] & 0xF
    pool = m.u64(m.b + SOUND_POOL); stride = m.u32(m.b + SOUND_STRIDE)
    arr = m.u64(pool + bucket * 0x8AD0 + 0x8AB8)
    pbase = m.u64(m.b + PCM_POOL); pcount = m.u32(m.b + PCM_POOL + 8); pstride = m.u32(m.b + PCM_POOL + 0xc)
    out = []; todo = [sound]; seen = set()
    while todo:
        x = todo.pop()
        if x in seen or len(seen) > 16: continue
        seen.add(x)
        vt = m.rva(m.u64(x))
        if vt == VT_CHANNEL_SOUND:
            pid = m.u16(x + 0x21c); ch = m.u16(x + 0x21e)
            if pid is None or pid >= (pcount or 0): continue
            src = pbase + pid * pstride; d = m.u64(src + 0x60)
            ok = d and m.rva(m.u64(d)) == VT_OPUS
            e = {"channel_sound": hex(x), "channel": ch, "pcm_source_id": pid, "pcm_source": hex(src),
                 "pcm_source_vtable": hex(m.rva(m.u64(src)) or 0), "decoder": hex(d or 0), "opus": bool(ok)}
            if ok:
                sid = m.i32(d + 0x5b58)
                st = m.rd(m.b + APU_STREAMS + sid * 12, 12) if 0 <= sid < 256 else None
                e.update({"stream": sid, "channels": m.u8(d + 0xe0)})
                if st: e.update(dict(zip(["state", "output_bytes", "slot"], struct.unpack("<IIi", st))))
            out.append(e)
        else:
            todo += [arr + k * stride for k in children(m, x)]
    return out


def track_info(m, t):
    if not t: return None
    vt = m.u64(t)
    meta = m.u64(t + 0x78)
    tid = m.u16(meta + 8) if meta else None
    info = {"addr": hex(t), "vtable": hex(m.rva(vt)) if m.rva(vt) else None, "is_track": m.rva(vt) == VT_TRACK,
            "start_80": m.f64(t + 0x80), "offset_88": m.f64(t + 0x88), "timer_id": tid,
            "dur_350": m.f64(t + 0x350), "x328": hex(m.u64(t + 0x328) or 0),
            "sounds": {"340": resolve_sound(m, t + 0x340), "348": resolve_sound(m, t + 0x348)},
            "decoders_340": sound_decoders(m, t + 0x340), "decoders_348": sound_decoders(m, t + 0x348)}
    return info


def stations(m, only=None):
    owner = m.u64(m.b + OWNER_GLOBAL)
    if not owner: return []
    n = m.u32(owner + 0x840) or 0; out = []
    for i in range(min(n, 512)):
        obj = m.u64(owner + 0x40 + i * 8)
        if not obj: continue
        rec = m.u64(obj + 0x360); sid = m.u32(rec + 8) if rec else None
        if only is not None and sid != only: continue
        ne = m.u32(obj + 0x354) or 0; arr = m.u64(obj + 0x358)
        emitters = []
        for k in range(min(ne, 64)):
            e = m.u64(arr + k * 8) if arr else None
            if e: emitters.append({"addr": hex(e), "vtable": hex(m.rva(m.u64(e)) or 0)})
        st = {"index": i, "id": f"{sid:08x}" if sid is not None else None, "object": hex(obj),
              "current": track_info(m, m.u64(obj + 0x20)), "next": track_info(m, m.u64(obj + 0x28)),
              "emitters": emitters}
        if only is not None or (st["current"] and any(s and s.get("sound") for s in st["current"]["sounds"].values())) or emitters:
            out.append(st)
    return out


def owners(m, targets, depth):
    """Pointer chains back from each target: {target: [[(holder, offset_guess, vtable_guess)], ...]}"""
    levels = []; frontier = set(targets)
    for lvl in range(depth):
        hits = m.scan(list(frontier))
        nxt = set(); level = []
        for a, v in hits:
            # guess the holder object's start: nearest preceding qword that is an image pointer (a vtable)
            start, vt = None, None
            blob = m.rd(a - 0x400, 0x408) or b""
            for back in range(0, min(len(blob), 0x408) - 7, 8):
                q = struct.unpack_from("<Q", blob, len(blob) - 8 - back)[0]
                if m.rva(q) and 0x5f41000 <= m.rva(q) < 0x67e2000:
                    start, vt = a - back, m.rva(q); break
            level.append({"at": hex(a), "points_to": hex(v), "holder": hex(start) if start else None,
                          "offset": hex(a - start) if start else None, "holder_vtable": hex(vt) if vt else None})
            if start: nxt.add(start)
        levels.append(level); frontier = nxt
        if not frontier: break
    return levels


def snapshot(m, a, deep):
    rep = {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "apu": apu_state(m),
           "media_volume": m.i32(m.b + MEDIA_VOLUME), "media_smooth": m.f32(m.b + MEDIA_SMOOTH)}
    decs = find_decoders(m)
    rep["decoders"] = [decoder_fields(m, d, k) for d, k in decs]
    rep["decoder_counts"] = {k: sum(1 for _, kk in decs if kk == k) for k in ("opus", "xma", "pcm")}
    if deep:
        rep["stations"] = stations(m, a.station)
        t1 = timers(m); time.sleep(0.5); t2 = timers(m)
        rep["timers"] = {i: {"value": t2.get(i), "rate": (t2[i] - t1[i]) / 0.5 if i in t1 and i in t2 and t1[i] is not None and t2[i] is not None else None} for i in t2}
        if a.owners:
            rep["owners_of_opus_decoders"] = owners(m, [d for d, k in decs if k == "opus"], a.owners)
            sounds = []
            for st in rep["stations"]:
                for which in ("current", "next"):
                    tr = st.get(which)
                    if tr:
                        for s in tr["sounds"].values():
                            if s and s.get("sound"): sounds.append(int(s["sound"], 16))
            rep["owners_of_track_sounds"] = owners(m, sounds, a.owners)
            # where the two graphs meet
            dec_side = {e["holder"] for lvl in rep["owners_of_opus_decoders"] for e in lvl if e["holder"]}
            snd_side = {e["holder"] for lvl in rep["owners_of_track_sounds"] for e in lvl if e["holder"]}
            rep["meeting_points"] = sorted(dec_side & snd_side)
    return rep


def summary(rep):
    ap = rep["apu"]
    print(f"Opus connection {ap['handle']} memory {ap['memory']} input {ap['connect_input']}")
    print(f"decoders: {rep['decoder_counts']}  made(live counter) {ap['decoders_made_live']}  stream-channel {ap['stream_channel_decoders']}/{ap['stream_channel_decoder_limit']}")
    print(f"Media volume {rep['media_volume']} (smoothed {rep['media_smooth']})")
    print(f"active Opus streams: {len(ap['streams'])}")
    for sid, s in sorted(ap["streams"].items()):
        print(f"  stream {sid:3}: {s['state_name']:12} slot {s['slot']:4} last output {s['output_bytes']} bytes")
    for d in rep["decoders"]:
        if d["kind"] == "opus":
            print(f"  opus decoder {d['addr']} stream {d['stream']} ch {d['channels']} rate {d['rate']} fmt {d['format']} block {d['block']} read {d['blocks'][0]['read_ptr']}/{d['blocks'][1]['read_ptr']}")
    for st in rep.get("stations", []):
        cur = st["current"]
        line = f"station #{st['index']} {st['id']} emitters {len(st['emitters'])}"
        if cur:
            snd = cur["sounds"]["340"]
            line += f" | track {cur['addr']} start {cur['start_80']} timer {cur['timer_id']} sound340 {snd and snd.get('sound')} state {snd and snd.get('state_fe')} t {snd and snd.get('time_170')}"
            for d in cur["decoders_340"]:
                line += f"\n    ch#{d['channel']} pcm source {d['pcm_source_id']:#x} decoder {d['decoder']} stream {d.get('stream')} channels {d.get('channels')} bytes {d.get('output_bytes')}"
        print(line)
    if "timers" in rep:
        print("timers (id: value, rate per s):", ", ".join(f"{i}:{v['value']:.1f}/{v['rate']}" for i, v in rep["timers"].items() if v["value"] is not None))
    if "meeting_points" in rep:
        print("objects reached from both an Opus decoder and a track sound:", rep["meeting_points"] or "none")


def main():
    ap = argparse.ArgumentParser(description="Read-only map of the radio's in-engine audio path.")
    ap.add_argument("--pid", type=int); ap.add_argument("--base", type=lambda s: int(s, 16))
    ap.add_argument("--static", action="store_true", help="check the cached image only")
    ap.add_argument("--watch", type=float, default=0, help="seconds to watch Opus streams/decoders come and go")
    ap.add_argument("--owners", type=int, default=0, help="pointer levels to follow back from decoders and track sounds")
    ap.add_argument("--station", type=lambda s: int(s, 16), help="station id (hex) to report")
    ap.add_argument("--chain", action="store_true", help="fast: only each playing station's track -> sound -> decoder chain")
    ap.add_argument("--out", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "out"))
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    if a.static:
        rep = static_report()
        print(json.dumps(rep, indent=1))
        json.dump(rep, open(os.path.join(a.out, "audio-path-static.json"), "w"), indent=1)
        return
    pid = a.pid or find_pid(); base = a.base or find_base()
    if not pid or not base: raise SystemExit("game not found (pid/base); start it or pass --pid/--base")
    m = Mem(pid, base)
    pe = m.u32(base + 0x3c); stamp = m.u32(base + pe + 8)
    if stamp != BUILD: print(f"warning: build {stamp:#x}; offsets are for {BUILD:#x}")
    if a.chain:
        for st in stations(m, a.station):
            cur = st["current"]
            if not cur: continue
            print(f"station #{st['index']} {st['id']} track {cur['addr']} emitters {len(st['emitters'])}")
            for which in ("decoders_340", "decoders_348"):
                for d in cur[which]:
                    print(f"  {which[-3:]} ch#{d['channel']} pcm source {d['pcm_source_id']:#x} decoder {d['decoder']} stream {d.get('stream')} channels {d.get('channels')} state {d.get('state')} bytes {d.get('output_bytes')}")
        return
    if a.watch:
        prev = {}; end = time.time() + a.watch
        while time.time() < end:
            st = apu_state(m)["streams"]
            now = {k: (v["state_name"], v["slot"]) for k, v in st.items()}
            came = sorted(set(now) - set(prev)); went = sorted(set(prev) - set(now))
            print(f"{time.strftime('%H:%M:%S')} streams {len(now):3}  +{came}  -{went}", flush=True)
            prev = now; time.sleep(1)
        return
    rep = snapshot(m, a, deep=True)
    summary(rep)
    path = os.path.join(a.out, "audio-path.json")
    json.dump(rep, open(path, "w"), indent=1, default=str)
    print("wrote", path)


if __name__ == "__main__":
    main()
