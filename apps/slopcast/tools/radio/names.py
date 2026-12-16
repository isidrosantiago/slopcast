# Read-only: joaat every printable string in the title's file and its memory range; match station ids.
import sys, os, re, json
sys.path.insert(0, __import__("os").path.dirname(__file__))
from gamemem import Game
def joaat(s):
    h = 0
    for c in s:
        h = (h + c) & 0xffffffff; h = (h + (h << 10)) & 0xffffffff; h ^= h >> 6
    h = (h + (h << 3)) & 0xffffffff; h ^= h >> 11; h = (h + (h << 15)) & 0xffffffff
    return h
st = json.load(open(sys.argv[3]))
ids = {o["id"]: o for o in st}
found = {}
pat = re.compile(rb"[\x20-\x7e]{3,80}")
def scan(buf, where):
    for m in pat.finditer(buf):
        s = m.group()
        for v in {s, s.lower()}:
            h = joaat(v)
            if h in ids:
                found.setdefault(h, {})[v.decode()] = where
file = open(os.path.expandvars(r"%APPDATA%/app.skuza.vodka/cache/images/larp-image-b99f876b74d4a77f.dll"), "rb").read()
scan(file, "image")
print("image done", len(found), flush=True)
g = Game(int(sys.argv[1]), int(sys.argv[2], 16))
for base, size in g.regions():
    if not (0x1_0000_0000 <= base < 0x3_0000_0000): continue
    off = 0
    while off < size:
        n = min(16 << 20, size - off); b = g.rd(base + off, n)
        if b: scan(b, f"mem {base+off:#x}")
        off += n
print("memory done", len(found))
for o in st:
    names = found.get(o["id"], {})
    print(f"{o['i']:3} {o['id']:08x} f{o['flags']:02x}", ", ".join(f"{k} ({w.split()[0]})" for k, w in names.items()))
