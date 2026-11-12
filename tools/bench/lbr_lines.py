#!/usr/bin/env python3
# lbr_lines.py <lbr.data> <binary> [--kinds]: unique 64-byte code lines executed in a `perf record -j any,u -e ex_ret_brn_tkn:u -c 10007` run (LBR blocks), the lines that carry 50/90/99/99.9 % of the line visits,
# and with --kinds the executed text per symbol class (dw/dc/dc_x/_s/_f/crun...). Run the binary with CARC_NO_HUGE_TEXT=1 (perf cannot name the remapped text) under `setarch -R`. lane v9-xfoot, docs/spikes/v9-xfoot.md
# fplines.py <lbr.data> <binary> [--kinds] : unique 64B code lines executed (LBR any,u blocks), weighted visit counts, class table
import sys,re,subprocess,collections
import numpy as np
data,binp=sys.argv[1],sys.argv[2]
rl=subprocess.run(['readelf','-lW',binp],capture_output=True,text=True).stdout
T0=None
for l in rl.splitlines():
    p=l.split()
    if p and p[0]=='LOAD' and 'E' in (p[6]+(p[7] if len(p)>7 else '')) :
        T0=int(p[2],16); TSZ=int(p[5],16); FO=int(p[1],16)
delta=T0-FO
mm=subprocess.run(['perf','script','-i',data,'--show-mmap-events','-F','ip'],capture_output=True,text=True).stdout
MS=None
for l in mm.splitlines():
    if 'PERF_RECORD_MMAP2' in l and binp.split('/')[-1] in l and 'r-xp' in l:
        m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); MS=int(m.group(1),16); PGO=int(m.group(2),16)
delta=delta-MS+PGO
nm=subprocess.run(['nm','-S','-n',binp],capture_output=True,text=True).stdout
syms=[]
for l in nm.splitlines():
    p=l.split()
    if len(p)==4 and p[2] in 'tTwW': syms.append((int(p[0],16),int(p[1],16),p[3]))
NL=(T0+TSZ)//64+2
vis=np.zeros(NL,dtype=np.float64)
pr=subprocess.Popen(['perf','script','-i',data,'-F','brstackoff'],stdout=subprocess.PIPE,text=True)
ns=0; nb=0
dl=np.zeros(NL+1,dtype=np.int64)
for line in pr.stdout:
    es=line.split()
    if len(es)<2: continue
    ns+=1
    fr=[];to=[]
    for e in es:
        a=e.split('/'); fr.append(int(a[0],16)); to.append(int(a[1],16))
    for k in range(len(es)-1):
        s=to[k+1]+delta; e_=fr[k]+delta
        if not(T0<=s<T0+TSZ and T0<=e_<T0+TSZ and s<=e_ and e_-s<16384): continue
        a=s>>6; b=e_>>6
        dl[a]+=1; dl[b+1]-=1; nb+=1
vis=np.cumsum(dl)[:NL]
ex=vis>0
print('samples',ns,'blocks',nb,'text bytes',TSZ,'text lines',TSZ//64,'executed lines',int(ex.sum()),'= %.0f KB'%(ex.sum()*64/1024))
v=np.sort(vis[ex])[::-1]; cs=np.cumsum(v)/v.sum()
for q in (0.5,0.9,0.99,0.999):
    print('lines for %.1f%% of line-visits: %d (%.0f KB)'%(q*100,int(np.searchsorted(cs,q))+1,(np.searchsorted(cs,q)+1)*64/1024))
if '--kinds' in sys.argv:
    nmc=subprocess.run(['nm','-S','-n','-C',binp],capture_output=True,text=True).stdout
    syms=[]
    for l in nmc.splitlines():
        p=l.split(None,3)
        if len(p)==4 and p[2] in 'tTwW': syms.append((int(p[0],16),int(p[1],16),p[3]))
    def kind(n):
        m=re.search(r'::(u0_\d+_[sf]|dc\d+_x|dc\d+|dw\d+|crun\d+|ccm\d+|cra\d+|icochunk\d+|setchunk\d+|icoloop\d+|setloop\d+|static_eval\w*|grp\d+\w*|gcp\d+\w*|gcm\d+\w*|winit_\d+|init\d+|p\d+|xflip\w*)$',n)
        if m:
            x=m.group(1)
            return re.sub(r'\d+','N',x) if not x.startswith('u0_') else 'u0_'+x[-1]
        if 'carcilator_rt' in n: return 'rt'
        if n.startswith('core::') or n.startswith('<core::') or 'alloc::' in n or 'std::' in n or 'hashbrown' in n or 'smallvec' in n: return 'std/alloc'
        if n.startswith('n_top') or n.startswith('n_c'): return 'gen:other'
        return 'other'
    kc=collections.defaultdict(lambda:[0,0,0,0.0])
    own=np.full(NL,-1,dtype=np.int32)
    for i,(a,s_,n) in enumerate(syms):
        if T0<=a<T0+TSZ:
            kc[kind(n)][0]+=s_; kc[kind(n)][1]+=1
            own[a>>6:((a+s_-1)>>6)+1]=i
    cls=[kind(n) for a,s_,n in syms]
    for L in np.nonzero(ex)[0]:
        o=own[L]; k=cls[o] if o>=0 else 'none'
        kc[k][2]+=1; kc[k][3]+=vis[L]
    print('%-12s %10s %7s %10s %10s %12s'%('class','textKB','syms','execKB','exec/text','visits(blocks)'))
    for k,(tb,ns_,el,vv) in sorted(kc.items(),key=lambda x:-x[1][2]):
        print('%-12s %10.0f %7d %10.0f %9.1f%% %12.0f'%(k,tb/1024,ns_,el*64/1024,100*el*64/max(tb,1),vv))
