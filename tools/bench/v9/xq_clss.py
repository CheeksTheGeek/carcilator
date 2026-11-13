#!/usr/bin/env python3
# clss.py <perf.data> <generated crates dir>: classify the samples of the u<d>_<u>_s four-state bodies by the operations in their bodies. lane v9-bp4s
import re,sys,subprocess,collections,glob,os
W='/mnt/ssd/carc-lanes/v9-bp4s/work'
data=sys.argv[1]; root=sys.argv[2]
txt=subprocess.run(['perf','report','-i',data,'--stdio','--no-children','--sort','sym','-n','--percent-limit','0'],capture_output=True,text=True).stdout
cnt=collections.Counter(); tot=0
for l in txt.splitlines():
    m=re.match(r'\s*([\d.]+)%\s+(\d+)\s+\[.\]\s+(\S+)',l)
    if not m: continue
    n=int(m.group(2)); tot+=n
    mm=re.search(r'\d+(u\d+_\d+_s)$',m.group(3))
    if mm: cnt[mm.group(1)]+=n
print('total',tot,'_s total',sum(cnt.values()),len(cnt))
# index sources
want=set(cnt)
bodies={}
for f in glob.glob(root+'/*/src/lib.rs'):
    lines=open(f,errors='replace').read().split('\n')
    i=0
    while i<len(lines):
        m=re.match(r'pub fn (u\d+_\d+_s)\(',lines[i])
        if m and m.group(1) in want:
            j=i+1
            while j<len(lines) and lines[j]!='}': j+=1
            bodies[m.group(1)]='\n'.join(lines[i:j]); 
            i=j
        i+=1
cls=collections.Counter()
ex={}
for u,n in cnt.items():
    b=bodies.get(u,'')
    ops=set(re.findall(r'\.(\w+)(?:::<[^>]*>)?\(',b))
    ops-= {'raw','sel','set_slice','from','into','len'}
    opsx=set(re.findall(r'(?:Qn|quad)::(\w+)',b))
    if not b: k='nosrc'
    elif not ops: k='movement'
    else: k='other:'+','.join(sorted(ops))[:40]
    cls[k]+=n
    ex.setdefault(k,u)
for k,v in cls.most_common(25): print(v,round(100*v/tot,2),k,ex[k])
