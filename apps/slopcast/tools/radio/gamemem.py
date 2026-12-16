# Read-only helpers for the running game's memory (radio research).
import ctypes, struct
from ctypes import wintypes as W
k=ctypes.WinDLL('kernel32', use_last_error=True)
k.OpenProcess.restype=W.HANDLE
k.ReadProcessMemory.argtypes=[W.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)]
class MBI(ctypes.Structure):
    _fields_=[('base',ctypes.c_uint64),('abase',ctypes.c_uint64),('aprot',W.DWORD),('part',W.WORD),('pad',W.WORD),('size',ctypes.c_uint64),('state',W.DWORD),('prot',W.DWORD),('type',W.DWORD),('pad2',W.DWORD)]
k.VirtualQueryEx.argtypes=[W.HANDLE, ctypes.c_void_p, ctypes.POINTER(MBI), ctypes.c_size_t]
class Game:
    def __init__(self, pid, base):
        self.h=k.OpenProcess(0x0010|0x0400, False, pid); self.base=base
        if not self.h: raise SystemExit(f"OpenProcess failed {ctypes.get_last_error()}")
    def rd(self,a,n):
        b=ctypes.create_string_buffer(n); got=ctypes.c_size_t()
        return b.raw if k.ReadProcessMemory(self.h, ctypes.c_void_p(a), b, n, ctypes.byref(got)) and got.value==n else None
    def u32(self,a):
        b=self.rd(a,4); return struct.unpack('<I',b)[0] if b else None
    def u64(self,a):
        b=self.rd(a,8); return struct.unpack('<Q',b)[0] if b else None
    def regions(self, private_only=True, most=2<<30):
        out=[]; a=0x10000
        while a<0x7fffffff0000:
            m=MBI()
            if not k.VirtualQueryEx(self.h, ctypes.c_void_p(a), ctypes.byref(m), ctypes.sizeof(m)) or m.size==0: break
            if m.state==0x1000 and m.prot in (0x02,0x04,0x20,0x40) and m.size<=most and (m.type==0x20000 or not private_only): out.append((m.base,m.size))
            a=m.base+m.size
        return out
    def owner(self): return self.u64(self.base+0xab5cdf8)
    def find_all(self, values, limit=40, regions=None):
        pats={v:struct.pack('<I',v) for v in values}; hits=[]
        for base,size in (regions or self.regions()):
            off=0
            while off<size:
                n=min(16<<20,size-off); b=self.rd(base+off,n)
                if b:
                    for v,p in pats.items():
                        i=b.find(p)
                        while i!=-1:
                            if i%4==0: hits.append((base+off+i,v))
                            i=b.find(p,i+1)
                off+=n
            if len(hits)>=limit*len(values): break
        return sorted(hits)
