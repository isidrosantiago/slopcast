# Read-only: for every station id, every 4-aligned place in the title's range holding it.
import sys, re, json, struct
sys.path.insert(0, __import__("os").path.dirname(__file__))
from gamemem import Game
g = Game(int(sys.argv[1]), int(sys.argv[2], 16))
st = json.load(open("stations.json"))
ids = {o["id"]: o for o in st}
pats = {i: struct.pack("<I", i) for i in ids}
regs = [(b, s) for b, s in g.regions(private_only=False) if 0x1_0000_0000 <= b < 0x3_0000_0000]
hits = {i: [] for i in ids}
for base, size in regs:
    off = 0
    while off < size:
        n = min(16 << 20, size - off); b = g.rd(base + off, n)
        if b:
            for v, p in pats.items():
                j = b.find(p)
                while j != -1:
                    if j % 4 == 0: hits[v].append(base + off + j)
                    j = b.find(p, j + 1)
        off += n
json.dump({f"{k:08x}": v for k, v in hits.items()}, open("allrefs.json", "w"))
print("done", sum(len(v) for v in hits.values()), "hits")
