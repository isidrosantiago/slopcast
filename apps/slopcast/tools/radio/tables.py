import json, re, collections
rows=[]
for line in open("classified.txt").read().splitlines()[1:]:
    p=line.split()
    i,key,f,n=int(p[0]),p[1],p[2],int(p[3])
    rows.append((i,key,f,n))
hits=json.load(open("allrefs.json")); st={f"{o['id']:08x}":o for o in json.load(open("stations.json"))}
# recompute 'other' hits per station like classify (without the game): drop record, list window; neighbours unknown offline -> keep
LIST=(0x11106e500-0x2000,0x11106e500+0x2000)
per={}
for key,addrs in hits.items():
    o=st[key]; per[key]=[a for a in addrs if a!=o["rec"]+8 and not LIST[0]<=a<LIST[1]]
# a 64 KB block hit by many different stations is a general table
blk=collections.defaultdict(set)
for key,addrs in per.items():
    for a in addrs: blk[a>>16].add(key)
general={b for b,ks in blk.items() if len(ks)>=8}
print("general blocks:", ", ".join(f"{b<<16:#x}({len(blk[b])})" for b in sorted(general)))
out=[]
for o in sorted(st.values(), key=lambda o:o["i"]):
    key=f"{o['id']:08x}"; spec=[a for a in per[key] if (a>>16) not in general]
    out.append((len(spec),o["i"],key,o["flags"],spec))
print("specific refs -> stations:", collections.Counter(min(x[0],5) for x in out))
for n,i,key,f,spec in out:
    if f & 0x10 or key=="5a9bf03c":
        print(f"{i:3} {key} f{f:02x} {n:2} "+" ".join(f"{a:#x}" for a in spec[:5]))
