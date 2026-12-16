import sys, json, struct
sys.path.insert(0, __import__("os").path.dirname(__file__))
from gamemem import Game
g = Game(int(sys.argv[1]), int(sys.argv[2], 16))
st = json.load(open("stations.json")); hits = json.load(open("allrefs.json"))
LIST = (0x11106e500 - 0x2000, 0x11106e500 + 0x2000)
rows = []
for o in st:
    i = o["id"]; key = f"{i:08x}"; other = []
    for a in hits.get(key, []):
        if a == o["rec"] + 8 or LIST[0] <= a < LIST[1]: continue
        nb, pb = g.u32(a + 4), g.u32(a - 4)
        if nb == i or pb == i: continue  # name/logo entry or its copy
        other.append(a)
    rows.append((o["i"], key, o["flags"], other))
vis = [r for r in rows if r[2] in (0x00,) or r[0] < 23]
print("index id flags  other-refs")
for i, key, f, other in rows:
    print(f"{i:3} {key} f{f:02x} {len(other):3}  " + " ".join(f"{a:#x}" for a in other[:6]))
