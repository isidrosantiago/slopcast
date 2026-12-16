# Read-only: watch the title's streaming memory totals and one mip slot over time (crash of 2026-12-16).
#
#   python streamwatch.py [--pid N] [--base 0x...] [--slot 1179] [--every 2] [--seconds 600]
#
# Prints, every --every seconds:
#   the five signed totals t+0x9c3e120/128/130/138/140 (bytes; t+0x43c50a0 adds each job's
#   [job+0x28..+0x38] << 12 to them and int3s when one goes negative),
#   t+0x9c3e118 / t+0x9c3e11c (mip slots in use / allowed),
#   and the 16-byte mip slot --slot (g_tex_mip_slots = [t+0x9c3e108]; +0 texture, +0xa/+0xb request
#   counters that t+0x43c521b increments, +0xc levels requested, +0xd/+0xe levels).
# Never writes. Ctrl+C to stop.
import sys, os, time, struct, argparse
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gamemem import Game
from radiofeatures import find_pid, find_base, BUILD

TOTALS = [0x9c3e120, 0x9c3e128, 0x9c3e130, 0x9c3e138, 0x9c3e140]


def main():
    ap = argparse.ArgumentParser(description="Read-only watch of streaming totals and a mip slot.")
    ap.add_argument("--pid", type=int); ap.add_argument("--base", type=lambda s: int(s, 16))
    ap.add_argument("--slot", type=int, default=1179); ap.add_argument("--every", type=float, default=2.0)
    ap.add_argument("--seconds", type=float, default=600)
    a = ap.parse_args()
    pid = a.pid or find_pid(); base = a.base or find_base()
    if not pid or not base: raise SystemExit("game not found (pid/base)")
    g = Game(pid, base)
    pe = g.u32(base + 0x3c); stamp = g.u32(base + pe + 8)
    if stamp != BUILD: print(f"warning: build {stamp:#x}, offsets are for {BUILD:#x}")
    print("time     " + " ".join(f"t+{t:x}(MiB)" for t in TOTALS) + "  slots used/max  slot%d bytes" % a.slot)
    end = time.time() + a.seconds
    while time.time() < end:
        vals = []
        for t in TOTALS:
            b = g.rd(base + t, 8)
            vals.append(struct.unpack('<q', b)[0] / 2**20 if b else float('nan'))
        used, mx = g.u32(base + 0x9c3e118), g.u32(base + 0x9c3e11c)
        slots = g.u64(base + 0x9c3e108)
        sb = g.rd(slots + a.slot * 16, 16) if slots else None
        print(time.strftime("%H:%M:%S") + " " + " ".join(f"{v:12.1f}" for v in vals) + f"  {used}/{mx}  " + (sb.hex(" ") if sb else "-"), flush=True)
        time.sleep(a.every)


if __name__ == "__main__":
    main()
