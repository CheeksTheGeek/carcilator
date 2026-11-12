import sys,re,subprocess,collections,bisect
# usage: lbr.py perf.data syms.txt [dump.json]
data,symf=sys.argv[1],sys.argv[2]
p=subprocess.Popen(['perf','script','-i',data,'--show-mmap-events','-F','brstack'],stdout=subprocess.PIPE,text=True)
base=None; rng=collections.Counter()
for l in p.stdout:
    if 'PERF_RECORD_MMAP2' in l:
        if 'r-xp' in l and 'n_top' in l.split(']:')[-1]:
            m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); base=int(m.group(1),16)-int(m.group(2),16)-0x200000
        continue
    ents=l.split()
    prev=None
    # newest first; walk oldest->newest
    es=[]
    for e in ents:
        f=e.split('/')
        try: es.append((int(f[0],16),int(f[1],16)))
        except: pass
    es.reverse()
    for i in range(1,len(es)):
        s=es[i-1][1]; e=es[i][0]   # target of older .. source of newer
        if e>=s and e-s<4096: rng[(s-base,e-base)]+=1
cov=bytearray(0x1000000)
for (s,e),c in rng.items():
    if 0<=s<len(cov) and e<len(cov): cov[s:e+1]=b'\x01'*(e-s+1)
syms=[]
for l in open(symf):
    q=l.split(None,3); syms.append((int(q[0],16),int(q[1],16),q[3].strip()))
def cls(name):
    m=re.search(r'::(dw\d+|dc\d+_x|dc\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|crun\w*|ccm\w*)(?:\b|$)',name)
    return re.sub(r'\d+','N',m.group(1)) if m else 'other'
agg=collections.defaultdict(lambda:[0,0,0,0])  # exec bytes, lines touched, text bytes, nfuncs touched
for s,sz,n in syms:
    k=cls(n); a=agg[k]; a[2]+=sz
    eb=sum(cov[s:s+sz]) if sz else 0
    a[0]+=eb
    if eb: 
        a[3]+=1
        lines=set(i>>6 for i in range(s,s+sz) if cov[i]); a[1]+=len(lines)
print('ranges',len(rng))
tot=[0,0,0]
for k,a in sorted(agg.items(),key=lambda kv:-kv[1][1]):
    print(f'{k:8s} exec {a[0]/1024:8.1f} KB  lines {a[1]*64/1024:8.1f} KB  density {a[0]/max(1,a[1]*64):5.2f}  text {a[2]/1024:8.0f} KB  funcs {a[3]}')
    tot[0]+=a[0];tot[1]+=a[1]*64
print('TOTAL exec KB',tot[0]/1024,'lines KB',tot[1]/1024)
