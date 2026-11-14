#!/usr/bin/env python3
# copies.py exe addrs.txt census.tsv win... : among EXECUTED functions of a class, how many are copies of each other (digit-normalised hash), by executed bytes
import sys,re,subprocess,struct,bisect,collections
exe,addrf,cen=sys.argv[1:4]; wins=sys.argv[4:]
addrs=[int(x,16) for x in open(addrf).read().split()]
ilen={addrs[i]:addrs[i+1]-addrs[i] for i in range(len(addrs)-1)}
syms=[]
for l in subprocess.run(['nm','-S','--defined-only',exe],capture_output=True,text=True).stdout.splitlines():
    q=l.split(None,3)
    if len(q)==4 and q[2] in 'tTwW': syms.append((int(q[0],16),int(q[1],16),q[3].strip()))
syms.sort(); starts=[s[0] for s in syms]
# census by name (mangled name contains the fn name as <len>name)
H={}
for l in open(cen):
    cr,n,c,b,h1,h2=l.rstrip('\n').split('\t'); H.setdefault(n,[]).append((cr,c,int(b),h1,h2))
def fname(m):
    for n in re.findall(r'\d+([A-Za-z_][A-Za-z0-9_]*)',m)[::-1]:
        if n in H: return n
    return None
exe_b=collections.defaultdict(int); dyn=collections.defaultdict(int)
for w in wins:
    for a,c in struct.iter_unpack('<II',open(w,'rb').read()):
        i=bisect.bisect_right(starts,a)-1
        if i<0 or a>=starts[i]+max(syms[i][1],1): continue
        exe_b[i]+=ilen.get(a,4); dyn[i]+=c
nw=len(wins)
by=collections.defaultdict(list)
for i,b in exe_b.items():
    n=fname(syms[i][2])
    if n is None: continue
    cr,c,sz,h1,h2=H[n][0]
    by[c].append((n,b/nw,dyn[i]/nw,sz,h1,syms[i][1]))
print('class  funcs  exec KB  textKB | distinct(alldigits) | exec KB saved if copies shared (keep 1 per class) | top-2000-by-dyn: distinct')
for c,v in sorted(by.items(),key=lambda kv:-sum(x[1] for x in kv[1])):
    tot=sum(x[1] for x in v); text=sum(x[5] for x in v)
    g=collections.defaultdict(list)
    for x in v: g[x[4]].append(x)
    saved=sum(sum(y[1] for y in l)-max(y[1] for y in l) for l in g.values())
    top=sorted(v,key=lambda x:-x[2])[:2000]; dtop=len(set(x[4] for x in top))
    print(f'{c:6s} {len(v):6d} {tot/1024:8.1f} {text/1024:8.1f} | {len(g):6d} | {saved/1024:8.1f} ({100*saved/max(tot,1):.0f}%) | {len(top)} funcs, {dtop} distinct')
