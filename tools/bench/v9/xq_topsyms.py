#!/usr/bin/env python3
# topsyms.py <a.data> <b.data>: share of the symbol classes (dc, dc_x, _s, dw, crun, ...) in two perf records (fixed-period records: shares of instructions). lane v9-bp4s
import re,sys,subprocess,collections
def load(data):
    txt=subprocess.run(['perf','report','-i',data,'--stdio','--no-children','--sort','dso,sym','-n','--percent-limit','0'],capture_output=True,text=True).stdout
    c=collections.Counter(); tot=0
    for l in txt.splitlines():
        m=re.match(r'\s*([\d.]+)%\s+(\d+)\s+(\S+)\s+\[.\]\s+(\S+)',l)
        if not m: continue
        n=int(m.group(2)); tot+=n; raw=m.group(4)
        mm=re.search(r'\d+(dc\d+_x|dc\d+|dw\d+|crun\d+|ccm\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|static_eval|run_dirty|xflip)$',raw)
        k=mm.group(1) if mm else ('RT:'+raw[-40:] if 'carcilator_rt' in raw else raw[-30:])
        k=re.sub(r'u\d+_\d+_s','u_s',k); k=re.sub(r'u\d+_\d+_f','u_f',k); k=re.sub(r'^u\d+_\d+$','u_plain',k); k=re.sub(r'dc\d+_x','dc_x',k); k=re.sub(r'^dc\d+$','dc',k); k=re.sub(r'^dw\d+$','dw',k); k=re.sub(r'^crun\d+$','crun',k)
        c[k]+=n
    return c,tot
a,ta=load(sys.argv[1]); b,tb=load(sys.argv[2])
print(ta,tb)
keys=set(a)|set(b)
rows=sorted(keys,key=lambda k:-(abs(b.get(k,0)/tb-a.get(k,0)/ta)))
for k in rows[:25]: print(f"{k[:50]:50s} {a.get(k,0)/ta*100:6.2f}% {b.get(k,0)/tb*100:6.2f}%")
