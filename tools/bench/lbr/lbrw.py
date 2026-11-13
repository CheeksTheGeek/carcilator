import sys,re,subprocess,collections
data,symf=sys.argv[1],sys.argv[2]
p=subprocess.Popen(['perf','script','-i',data,'--show-mmap-events','-F','brstack'],stdout=subprocess.PIPE,text=True)
base=None; rng=collections.Counter()
for l in p.stdout:
    if 'PERF_RECORD_MMAP2' in l:
        if 'r-xp' in l and 'n_top' in l.split(']:')[-1]:
            m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); base=int(m.group(1),16)-int(m.group(2),16)-0x200000
        continue
    es=[]
    for e in l.split():
        f=e.split('/')
        try: es.append((int(f[0],16),int(f[1],16)))
        except: pass
    es.reverse()
    for i in range(1,len(es)):
        s=es[i-1][1]; e=es[i][0]
        if e>=s and e-s<4096: rng[(s-base,e-base)]+=1
N=1<<25
hits=[0]*0
import array
h=array.array('I',[0])*N
for (s,e),c in rng.items():
    if 0<=s<N and e<N:
        for a in range(s,e+1): h[a]+=c
syms=[]
for l in open(symf):
    q=l.split(None,3); syms.append((int(q[0],16),int(q[1],16),q[3].strip()))
def cls(name):
    m=re.search(r'::(dw\d+|dc\d+_x|dc\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|crun\w*|ccm\w*)(?:\b|$)',name)
    return re.sub(r'\d+','N',m.group(1)) if m else 'other'
th=[1,4,16,64,256]
agg=collections.defaultdict(lambda:[0]*len(th))
for s,sz,n in syms:
    k=cls(n)
    for i in range(s,s+sz,64):
        mx=max(h[i:min(i+64,s+sz)]) if sz else 0
        for j,t in enumerate(th):
            if mx>=t: agg[k][j]+=1
print('line footprint KB with max-byte-hit >= threshold', th, ' (hits = LBR range observations)')
tot=[0]*len(th)
for k,a in sorted(agg.items(),key=lambda kv:-kv[1][0]):
    print(f'{k:8s}'+''.join(f'{x*64/1024:9.1f}' for x in a))
    tot=[x+y for x,y in zip(tot,a)]
print('TOTAL   '+''.join(f'{x*64/1024:9.1f}' for x in tot))
