#!/usr/bin/env python3
"""fp.py perf.data exe : executed-bytes footprint (LBR) by symbol class; uses vaddr=load_bias-adjusted."""
import sys,re,subprocess,collections
data,exe=sys.argv[1:3]
p=subprocess.Popen(['perf','script','-i',data,'--show-mmap-events','-F','brstack'],stdout=subprocess.PIPE,text=True)
base=None; rng=collections.Counter(); nsamp=0
name=exe.split('/')[-1]
for l in p.stdout:
    if 'PERF_RECORD_MMAP2' in l:
        if 'r-xp' in l and exe in l:
            m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); base=int(m.group(1),16)-int(m.group(2),16)-0x200000
        continue
    if base is None: continue
    nsamp+=1
    es=[]
    for e in l.split():
        f=e.split('/')
        try: es.append((int(f[0],16),int(f[1],16)))
        except: pass
    es.reverse()
    for i in range(1,len(es)):
        s=es[i-1][1]; e=es[i][0]
        if e>=s and e-s<4096: rng[(s-base,e-base)]+=1
N=0x2000000
cov=bytearray(N)
for (s,e),c in rng.items():
    if 0<=s<N and e<N: cov[s:e+1]=b'\x01'*(e-s+1)
syms=[]
for l in subprocess.run(['nm','-C','-S','--defined-only',exe],capture_output=True,text=True).stdout.splitlines():
    q=l.split(None,3)
    if len(q)==4 and q[2] in 'tTwW':
        syms.append((int(q[0],16),int(q[1],16),q[3].strip()))
def cls(n):
    m=re.search(r'::(dw\d+|dc\d+_x|dc\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|u\d+_f|u\d+_s|u\d+|crun\w*|cra\d+_\d+|ccm\w*|_s\d*|static_eval\w*|trig\w*)(?:\b|$)',n)
    return re.sub(r'\d+','N',m.group(1)) if m else 'other'
agg=collections.defaultdict(lambda:[0,0,0,0])
for s,sz,n in syms:
    k=cls(n); a=agg[k]; a[2]+=sz
    eb=sum(cov[s:s+sz]) if sz else 0
    a[0]+=eb
    if eb:
        a[3]+=1; a[1]+=len(set(i>>6 for i in range(s,s+sz) if cov[i]))
print('samples',nsamp,'ranges',len(rng))
tot=[0,0]
for k,a in sorted(agg.items(),key=lambda kv:-kv[1][1]):
    print(f'{k:10s} exec {a[0]/1024:8.1f} KB  lines {a[1]*64/1024:8.1f} KB  density {a[0]/max(1,a[1]*64):5.2f}  text {a[2]/1024:8.0f} KB  funcs {a[3]}')
    tot[0]+=a[0];tot[1]+=a[1]*64
print('TOTAL exec KB %.0f  lines KB %.0f'%(tot[0]/1024,tot[1]/1024))
