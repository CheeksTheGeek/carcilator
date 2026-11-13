#!/usr/bin/env python3
import sys,re,subprocess,collections
data=sys.argv[1]; top=int(sys.argv[2]) if len(sys.argv)>2 else 0
out=subprocess.run(['perf','report','-i',data,'--no-children','--sort','sym','-F','overhead,sample,sym'],capture_output=True,text=True).stdout
def dem(n):
    return n
cl=collections.Counter(); tot=0; rows=[]
for l in out.splitlines():
    m=re.match(r'\s*([\d.]+)%\s+(\d+)\s+\[\.\]\s+(\S+)',l)
    if not m: continue
    pc=float(m.group(1)); n=m.group(3); rows.append((pc,n))
    mm=re.search(r'\d+(dw\d+|dc\d+_x|dc\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|crun\d*|cra\d+_\d+|ccm\d*|static_eval|trig_\w+|real_main)$',n)
    k=re.sub(r'\d+','N',mm.group(1)) if mm else ('rt:'+re.sub(r'.*(?:6native|rt)\d*','',n)[:30] if 'carcilator_rt' in n else 'other')
    cl[k]+=pc
print(' '.join(f'{k}={v:.1f}' for k,v in cl.most_common(14)))
for pc,n in sorted(rows,reverse=True)[:top]: print(f'{pc:6.2f} {n[-60:]}')
