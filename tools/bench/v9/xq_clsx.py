#!/usr/bin/env python3
# clsx.py <perf.data> <generated crates dir (.Vsim_rsn/c)>: classify the samples of the dc<N>_x slow sequences by the operations of the four-state bodies of the units they call (move / pointwise / wide / other). lane v9-bp4s
import re,sys,subprocess,collections,glob,os
data=sys.argv[1]; root=sys.argv[2]
txt=subprocess.run(['perf','report','-i',data,'--stdio','--no-children','--sort','sym','-n','--percent-limit','0'],capture_output=True,text=True).stdout
cnt=collections.Counter(); tot=0
for l in txt.splitlines():
    m=re.match(r'\s*([\d.]+)%\s+(\d+)\s+\[.\]\s+(\S+)',l)
    if not m: continue
    n=int(m.group(2)); tot+=n
    mm=re.search(r'\d+(dc\d+_x)$',m.group(3))
    if mm: cnt[mm.group(1)]+=n
print('total',tot,'dc_x total',sum(cnt.values()),len(cnt))
sb={}  # unit -> class
dcx={}
want=set(cnt)
PW={'raw','sel','set_slice','put','zero','rep','and','or','not','xor','xnor','from','into','len','ext','zext','sext','red_or','red_and','red_xor','log_not','log_or','log_and','eq','ne','mux','truth'}
MOVE={'raw','sel','set_slice','put','zero','rep','from','into','len','ext'}
for f in glob.glob(root+'/*/src/lib.rs'):
    lines=open(f,errors='replace').read().split('\n')
    i=0
    while i<len(lines):
        L=lines[i]
        m=re.match(r'pub fn (u\d+_\d+)_s\(',L)
        if m:
            j=i+1
            while j<len(lines) and lines[j]!='}': j+=1
            b='\n'.join(lines[i:j])
            ops=set(re.findall(r'\.(\w+)(?:::<[^>]*>)?\(',b))|set(re.findall(r'qp::(qsel_pl|qput_pl)',b))
            ops-={'qsel_pl','qput_pl'}
            if re.search(r'to_planes|from_planes',b): k='wide'
            elif ops<=MOVE: k='move'
            elif ops<=PW: k='pointwise'
            else: k='other'
            sb[m.group(1)]=k
            i=j
        else:
            m=re.match(r'pub\(crate\) fn (dc\d+_x)\(',L)
            if m and m.group(1) in want:
                dcx[m.group(1)]=re.findall(r'\b(u\d+_\d+)\(s\)',L)
        i+=1
cl=collections.Counter(); 
nunits=collections.Counter()
for d,n in cnt.items():
    us=dcx.get(d)
    if not us: cl['nosrc']+=n; continue
    ks=[sb.get(u,'fast-only') for u in us]
    for k in ks: cl[k]+=n/len(ks); nunits[k]+=1
for k,v in cl.most_common(): print(k,round(v),round(100*v/tot,2),nunits[k])
