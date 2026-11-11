import sys,re,subprocess,collections,pickle,numpy as np
# acct.py lbr.data binary mmap_base_hex period cycles out.pkl : per-byte execution estimate + function entry rates
data,binp,mbase,period,cycles,out=sys.argv[1],sys.argv[2],int(sys.argv[3],16),int(sys.argv[4]),float(sys.argv[5]),sys.argv[6]
rl=subprocess.run(['readelf','-lW',binp],capture_output=True,text=True).stdout
for l in rl.splitlines():
    p=l.split()
    if p and p[0]=='LOAD' and 'E' in p[6:7]+p[7:8]:
        T0=int(p[2],16); TSZ=int(p[5],16); FO=int(p[1],16)
off_to_v=T0-FO; mapoff=FO&~0xfff
def v(A): return A-mbase+mapoff+off_to_v
nm=subprocess.run(['nm','-S','-n',binp],capture_output=True,text=True).stdout
syms=[]
for l in nm.splitlines():
    p=l.split()
    if len(p)==4 and p[2] in 'tTwW': syms.append((int(p[0],16),int(p[1],16),p[3]))
dbyte=np.zeros(TSZ+1,dtype=np.int64); entry=collections.Counter(); ns=0
pr=subprocess.Popen(['perf','script','-i',data,'-F','brstack'],stdout=subprocess.PIPE,text=True)
for line in pr.stdout:
    es=line.split()
    if len(es)<2: continue
    ns+=1
    fr=[];to=[]
    for e in es:
        a=e.split('/'); fr.append(int(a[0],16)); to.append(int(a[1],16))
    for k in range(len(es)-1):
        s=v(to[k+1]); e_=v(fr[k])
        if not(T0<=s<T0+TSZ and T0<=e_<T0+TSZ and s<=e_ and e_-s<16384): continue
        e_=min(e_+4,T0+TSZ)
        dbyte[s-T0]+=1; dbyte[e_-T0]-=1; entry[s]+=1
scale=period/15.0
cb=np.cumsum(dbyte)[:TSZ]*scale
pickle.dump(dict(T0=T0,TSZ=TSZ,cb=cb,syms=syms,entry={a:c*scale for a,c in entry.items()},cycles=cycles,ns=ns),open(out,'wb'))
print('ns',ns,'ever bytes',int((cb>0).sum()))
