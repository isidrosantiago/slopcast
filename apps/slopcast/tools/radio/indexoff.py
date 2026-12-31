# WRITES ONE BYTE of the running game: turns the title's texture index off or on (missing logos, 2026-12-30).
#
#   python indexoff.py [--pid N] [--base 0x...]          say whether it is on
#   python indexoff.py --set off                         as another mod's texture pack (.ttpf) leaves it
#   python indexoff.py --set on                          only right after --set off
#
# t+0x929df18 is the index's on/off byte. The title clears it when it loads a texture pack, and then looks
# keys up without the index. Off is a state the title handles; on is only right while the index still
# matches the packs, so this turns it on only if nothing was loaded since: restart the game if unsure.
import sys, os, argparse, ctypes
from ctypes import wintypes as W
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gamemem import Game, k
from radiofeatures import find_pid, find_base, BUILD

INDEX_ON = 0x929df18


def main():
    ap = argparse.ArgumentParser(description="Reads or writes the texture index's on/off byte.")
    ap.add_argument("--pid", type=int); ap.add_argument("--base", type=lambda s: int(s, 16))
    ap.add_argument("--set", choices=["on", "off"])
    a = ap.parse_args()
    pid = a.pid or find_pid(); base = a.base or find_base()
    if not pid or not base: raise SystemExit("game not found (pid/base)")
    g = Game(pid, base)
    pe = g.u32(base + 0x3c); stamp = g.u32(base + pe + 8) if pe else None
    if stamp != BUILD: raise SystemExit(f"not build {BUILD:#x} at {base:#x} (found {stamp}): nothing done")
    now = g.rd(base + INDEX_ON, 1)
    if now not in (b"\0", b"\1"): raise SystemExit(f"the byte is {now}, not 0 or 1: nothing done")
    print("the texture index is", "on" if now == b"\1" else "off")
    if not a.set: return
    k.WriteProcessMemory.argtypes = [W.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)]
    h = k.OpenProcess(0x0008 | 0x0020, False, pid)  # PROCESS_VM_OPERATION | PROCESS_VM_WRITE
    if not h: raise SystemExit(f"OpenProcess failed {ctypes.get_last_error()}")
    new = b"\1" if a.set == "on" else b"\0"
    ok = k.WriteProcessMemory(h, ctypes.c_void_p(base + INDEX_ON), new, 1, None)
    k.CloseHandle(W.HANDLE(h))
    if not ok or g.rd(base + INDEX_ON, 1) != new: raise SystemExit("not written")
    print("now", a.set)


if __name__ == "__main__":
    main()
