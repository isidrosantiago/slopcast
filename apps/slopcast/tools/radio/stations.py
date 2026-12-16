# Read-only: dump the radio owner's 141 station objects (id, flags, record bytes).
import sys, struct, json
sys.path.insert(0, __import__("os").path.dirname(__file__))
from gamemem import Game
g = Game(int(sys.argv[1]), int(sys.argv[2], 16))
owner = g.owner()
n = g.u32(owner + 0x840)
out = []
for i in range(n):
    obj = g.u64(owner + 0x40 + i * 8)
    rec = g.u64(obj + 0x360)
    rb = g.rd(rec, 0x40) or b""
    out.append({"i": i, "obj": obj, "rec": rec, "flags": rb[1] if rb else None,
                "id": struct.unpack_from("<I", rb, 8)[0] if rb else None, "rb": rb.hex()})
json.dump(out, open(sys.argv[3], "w"), indent=0)
print(f"owner {owner:#x}: {n} objects")
for o in out:
    if o["id"] in (0x5a9bf03c,) or o["i"] < 2:
        print(o["i"], f"{o['id']:08x}", f"flags {o['flags']:#04x}", o["rb"])
