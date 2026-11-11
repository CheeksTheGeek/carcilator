import sys,re,subprocess,collections,numpy as np
# usage: fp.py lbr.data binary mmap_base_hex textoff_hex period [cycles]
data,binp,mbase,period=sys.argv[1],sys.argv[2],int(sys.argv[3],16),int(sys.argv[4])
cycles=float(sys.argv[5]) if len(sys.argv)>5 else 397000.
# text segment of the binary
rl=subprocess.run(['readelf','-lW',binp],capture_output=True,text=True).stdout
for l in rl.splitlines():
    p=l.split()
    if p and p[0]=='LOAD' and 'E' in p[6:7]+p[7:8]:
        T0=int(p[2],16); TSZ=int(p[5],16); FO=int(p[1],16)
off_to_v=T0-FO  # vaddr = fileoff + off_to_v ; mmap offset page-aligned
# mapping: runtime A -> vaddr = A - mbase + mapoff + off_to_v, mapoff given by 5th arg? derive: first LOAD E fileoff page
mapoff=FO&~0xfff
def v(A): return A-mbase+mapoff+off_to_v
KINDS=['crun','ccm','cra','dc','dw','icochunk','setchunk','icoloop','setloop','static_eval','grp','gcp','gcm','u0','wi','other']
def kind(s):
    for k in KINDS[:-1]:
        if re.search(r'\d+'+k+r'(\d|_|$)',s): return k
    return 'other'
nm=subprocess.run(['nm','-S','-n',binp],capture_output=True,text=True).stdout
syms=[]
for l in nm.splitlines():
    p=l.split()
    if len(p)==4 and p[2] in 'tTwW': syms.append((int(p[0],16),int(p[1],16),p[3]))
kid=np.full(TSZ,len(KINDS)-1,dtype=np.uint8)
fid=np.full(TSZ,-1,dtype=np.int32)
for i,(a,s,n) in enumerate(syms):
    if T0<=a<T0+TSZ:
        kid[a-T0:a-T0+s]=KINDS.index(kind(n)); fid[a-T0:a-T0+s]=i
dbyte=np.zeros(TSZ+1,dtype=np.int64)   # block executions covering each byte
dline=np.zeros(TSZ//64+2,dtype=np.int64) # block executions touching each line
nb=0;ns=0;nbad=0
cur=None
entry_cnt=collections.Counter()
import subprocess as sp
pr=sp.Popen(['perf','script','-i',data,'-F','brstack'],stdout=sp.PIPE,text=True)
for line in pr.stdout:
    es=line.split()
    if len(es)<2: continue
    ns+=1
    fr=[];to=[]
    for e in es:
        a=e.split('/'); fr.append(int(a[0],16)); to.append(int(a[1],16))
    # es newest first. block k: starts at to[k+1], ends at fr[k]
    for k in range(len(es)-1):
        s=v(to[k+1]); e_=v(fr[k])
        if not(T0<=s<T0+TSZ and T0<=e_<T0+TSZ and s<=e_ and e_-s<4096*4): nbad+=1; continue
        e_+=1   # at least the first byte of the branch instruction (jcc 2-6B; +3 avg)
        e_=min(e_+3,T0+TSZ)
        so=s-T0; eo=e_-T0
        dbyte[so]+=1; dbyte[eo]-=1
        dline[so>>6]+=1; dline[(eo-1>>6)+1]-=1
        nb+=1
        entry_cnt[s]+=1
scale=ns*period/(ns*(len(es)-1)) if False else period/15.0   # executions represented per block observation
Tt=ns*period
cb=np.cumsum(dbyte)[:TSZ]*scale      # est executions per run covering byte
cl=np.cumsum(dline)[:TSZ//64+1]*scale
print('samples',ns,'blocks',nb,'bad',nbad,'taken branches (est)',Tt)
# cycles cross-check: entries to crun1
for a,s,n in syms:
    if re.search(r'\d+crun1$',n): print('crun1 entry est executions',entry_cnt.get(a,0)*scale, n)
bk=np.minimum(1.0,cb/cycles)
lk=np.zeros(len(cl)); 
print('%-12s %9s %9s %10s %10s %10s %9s'%('kind','textB','funcs','ever_B','B/cycle','lines/cyc','instr?'))
tot=[0,0,0,0]
kl=kid[(np.arange(len(cl))*64).clip(0,TSZ-1)]
lp=np.minimum(1.0,cl/cycles)
nf=collections.Counter(kind(n) for a,s,n in syms)
for ki,k in enumerate(KINDS):
    m=(kid==ki); ml=(kl==ki)
    ever=int(((cb>0)&m).sum()); ebc=bk[m].sum(); els=lp[ml].sum()
    print('%-12s %9d %9d %10d %10.0f %10.0f'%(k,m.sum(),nf[k],ever,ebc,els))
    tot[0]+=m.sum(); tot[1]+=ever; tot[2]+=ebc; tot[3]+=els
print('%-12s %9d %9s %10d %10.0f %10.0f'%('TOTAL',*[tot[0],'',tot[1],tot[2],tot[3]]))
# line-rate histogram: lines by rate/cycle bucket
r=cl/cycles
h=[(0,0.01),(0.01,0.1),(0.1,0.5),(0.5,0.99),(0.99,1e9)]
print('lines by per-cycle execution rate:')
for lo,hi in h:
    mm=(r>lo)&(r<=hi) if lo>0 else (r>0)&(r<=hi)
    print('  (%g,%g] lines %d (%.0f KB)'%(lo,hi,mm.sum(),mm.sum()*64/1024))
np.save(data+'.cl.npy',cl); 
print('sum of line rates (line-touch events/cycle):',r.sum()/ (1.0))
for lo,hi in h:
    mm=(r>lo)&(r<=hi) if lo>0 else (r>0)&(r<=hi)
    print('  bucket (%g,%g]: touches/cycle %.0f'%(lo,hi,r[mm].sum()))
for ki,k in enumerate(KINDS):
    ml=(kl==ki)
    if r[ml].sum()>0: print('  kind %-8s touches/cycle %.0f  low-rate(<=0.5) touches %.0f lines %d'%(k,r[ml].sum(),r[ml&(r<=0.5)].sum(),(ml&(r<=0.5)&(r>0)).sum()))
# per-function: entry rate, bytes by class (byte-level rate relative to entry rate)
print('--- per-function structure (dc, crun, ccm, dw, u0)')
res=collections.defaultdict(lambda: np.zeros(6))  # kind -> [bytes, never, cond(<0.5 entry), ~always(>=0.5 entry), funcs, ran_funcs]
for i,(a,s,n) in enumerate(syms):
    k=kind(n)
    if k not in('dc','crun','ccm','dw','u0','cra'): continue
    if not(T0<=a<T0+TSZ): continue
    ent=entry_cnt.get(a,0)*scale
    seg=cb[a-T0:a-T0+s]
    res[k][0]+=s; res[k][4]+=1
    if ent<=0 and seg.max()<=0: res[k][1]+=s; continue
    res[k][5]+=1
    ref=max(ent,seg.max()*0.0+1e-9)
    # bytes executed at least once per entry (rate>=0.5 ent), fewer, never
    nev=(seg<=0).sum(); alw=(seg>=0.5*ent).sum() if ent>0 else 0
    res[k][1]+=nev; res[k][3]+=alw; res[k][2]+=s-nev-alw
for k,v in res.items(): print('%-6s bytes %9d never %9d (%.0f%%) cond %9d (%.0f%%) always-on-entry %9d (%.0f%%) funcs %d ran %d'%(k,v[0],v[1],100*v[1]/v[0],v[2],100*v[2]/v[0],v[3],100*v[3]/v[0],v[4],v[5]))
# dc functions: distribution of entry rates per cycle
er=np.array([entry_cnt.get(a,0)*scale/cycles for a,s,n in syms if kind(n)=='dc'])
print('dc entry rate/cycle: funcs %d, ==0: %d, <0.01: %d, <0.1: %d, <0.5: %d, >=0.5: %d, sum %.0f'%(len(er),(er==0).sum(),((er>0)&(er<0.01)).sum(),((er>=0.01)&(er<0.1)).sum(),((er>=0.1)&(er<0.5)).sum(),(er>=0.5).sum(),er.sum()))
print('--- low-rate (<=0.5/cycle) lines of dc by owning function entry-rate bin')
fl=np.zeros(len(cl),dtype=np.int32)-1
fo=np.zeros(len(syms))
# function entry rate array by function index
erate={}
for i,(a,s,n) in enumerate(syms):
    erate[i]=entry_cnt.get(a,0)*scale/cycles
bins=[(0,0.01),(0.01,0.1),(0.1,0.5),(0.5,1e9)]
acc=collections.defaultdict(lambda:[0,0.0])
for li in range(len(cl)):
    if not (0<r[li]<=0.5): continue
    b=li*64
    if b>=TSZ: break
    f=fid[b]
    if f<0 or kind(syms[f][2])!='dc': continue
    er_=erate[f]
    for bi,(lo,hi) in enumerate(bins):
        if lo<=er_<hi or (lo==0 and er_==0): acc[bi][0]+=1; acc[bi][1]+=r[li]; break
for bi,(lo,hi) in enumerate(bins): print('  func entry rate [%g,%g): lines %d (%.0f KB) touches/cycle %.0f'%(lo,hi,acc[bi][0],acc[bi][0]*64/1024,acc[bi][1]))
print('--- dc size by entry-rate bin')
bins2=[(-1,0),(0,0.01),(0.01,0.1),(0.1,0.5),(0.5,0.99),(0.99,1e9)]
for lo,hi in bins2:
    L=[s for i,(a,s,n) in enumerate(syms) if kind(n)=='dc' and ((erate[i]==0) if hi==0 else (lo<erate[i]<=hi))]
    print('  rate (%g,%g]: funcs %d total %d KB mean %d B'%(lo,hi,len(L),sum(L)//1024,(sum(L)//max(1,len(L)))))
print('--- dw group-skip model (expected bit tests per pass, independent Bernoulli on entry rates)')
pr_=np.zeros(1664)
for i,(a,s,n) in enumerate(syms):
    m=re.search(r'\d+dc(\d+)$',n)
    if m: pr_[int(m.group(1))]=min(1.0,erate[i])
for G in (1,2,4,8,16):
    tot=0
    for w in range(26):
        p=pr_[w*64:(w+1)*64]
        for g in range(0,64,G):
            q=1-np.prod(1-p[g:g+G])
            tot+= (1+q*G) if G>1 else 1
    print('  G=%d: tests/pass %.0f'%(G,tot))
