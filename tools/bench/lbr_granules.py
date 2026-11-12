#!/usr/bin/env python3
# lbr_granules.py <lbr.data> <line-tables binary> <main.rs> <out.pkl>: the executed 16-byte granules of an LBR run with their visit counts and llvm-symbolizer inline frames (pickle of (granule, visits, frames)).
# The binary must be a `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` build. lane v9-xfoot, docs/spikes/v9-xfoot.md
# lcls.py <lbr.data> <line-tables binary> <main.rs> [out.pkl]: executed 16-byte granules (LBR blocks) -> symbolizer inline chain -> (symbol class, construct) table of executed bytes
import sys,re,subprocess,collections,pickle
import numpy as np
data,binp,mainrs=sys.argv[1:4]
rl=subprocess.run(['readelf','-lW',binp],capture_output=True,text=True).stdout
for l in rl.splitlines():
    p=l.split()
    if p and p[0]=='LOAD' and 'E' in (p[6]+(p[7] if len(p)>7 else '')):
        T0=int(p[2],16); TSZ=int(p[5],16); FO=int(p[1],16)
mm=subprocess.run(['perf','script','-i',data,'--show-mmap-events','-F','ip'],capture_output=True,text=True).stdout
for l in mm.splitlines():
    if 'PERF_RECORD_MMAP2' in l and binp.split('/')[-1] in l and 'r-xp' in l:
        m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); MS=int(m.group(1),16); PGO=int(m.group(2),16)
delta=T0-FO-MS+PGO
NG=(T0+TSZ)//16+2
dl=np.zeros(NG+1,dtype=np.int64)
pr=subprocess.Popen(['perf','script','-i',data,'-F','brstackoff'],stdout=subprocess.PIPE,text=True)
for line in pr.stdout:
    es=line.split()
    if len(es)<2: continue
    fr=[];to=[]
    for e in es:
        a=e.split('/'); fr.append(int(a[0],16)); to.append(int(a[1],16))
    for k in range(len(es)-1):
        s=to[k+1]+delta; e_=fr[k]+delta
        if not(T0<=s<T0+TSZ and T0<=e_<T0+TSZ and s<=e_ and e_-s<16384): continue
        dl[s>>4]+=1; dl[(e_>>4)+1]-=1
vis=np.cumsum(dl)[:NG]
idx=np.nonzero(vis>0)[0]
print('executed 16B granules',len(idx),'= %.0f KB'%(len(idx)*16/1024))
inp='\n'.join('0x%x'%(g*16) for g in idx)+'\n'
r=subprocess.run(['/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer','--inlines','--no-demangle','--functions=linkage','-e',binp],input=inp,capture_output=True,text=True).stdout.split('\n\n')
def nm(sym):
    sym=sym.strip()
    if not sym.startswith('_R'): return sym
    for i in range(len(sym)-1,0,-1):
        m=re.match(r'(\d+)([A-Za-z_][A-Za-z0-9_]*)$',sym[i:])
        if m and len(m.group(2))==int(m.group(1)): return m.group(2)
    return sym
rows=[]
for g,b in zip(idx,r):
    ls=b.strip('\n').split('\n'); fr=[]
    for j in range(0,len(ls)-1,2):
        loc=ls[j+1]; p,_,c=loc.rpartition(':'); p,_,l=p.rpartition(':')
        fr.append((ls[j],p,int(l) if l.isdigit() else 0,int(c) if c.isdigit() else 0))
    rows.append((int(g),float(vis[g]),fr))
pickle.dump(rows,open(sys.argv[4] if len(sys.argv)>4 else binp.split('/')[-1]+'.lcls.pkl','wb'))
print('symbolized',len(rows))
