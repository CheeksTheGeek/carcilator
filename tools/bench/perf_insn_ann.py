#!/usr/bin/env python3
# perf_insn_ann.py (lane v9-xtop; docs/spikes/v9-xtop.md)
# ipann.py <perf.data> <binary> <symbol suffix e.g. dw8> [topN]: annotate disassembly of a function with per-IP sample counts
import subprocess,sys,re,collections
data,binp,fn=sys.argv[1:4]; topn=int(sys.argv[4]) if len(sys.argv)>4 else 60
txt=subprocess.run(['perf','script','-i',data,'--show-mmap-events','-F','ip'],capture_output=True,text=True).stdout
start=None; ips=collections.Counter()
for l in txt.splitlines():
    if 'PERF_RECORD_MMAP2' in l and binp.split('/')[-1] in l and 'r-xp' in l:
        m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); start=int(m.group(1),16); pgoff=int(m.group(2),16)
    elif l.strip() and 'PERF_RECORD' not in l:
        try: ips[int(l.strip(),16)]+=1
        except: pass
VB=0x1000
h={ip-start+pgoff+VB:c for ip,c in ips.items() if start<=ip<start+0x1000000}
nm=subprocess.run(['nm','-n','--defined-only',binp],capture_output=True,text=True).stdout.splitlines()
syms=[(int(l.split()[0],16),l.split()[2]) for l in nm if len(l.split())==3 and l.split()[1] in 'tT']
lo=hi=None
for i,(a,n) in enumerate(syms):
    if re.search(r'\d+'+fn+r'$',n) and n.endswith(fn): lo=a; hi=syms[i+1][0]; name=n; break
print('function',name,hex(lo),hex(hi),'size',hi-lo)
tot=sum(c for a,c in h.items() if lo<=a<hi); allc=sum(h.values())
print('samples in function',tot,'of',allc)
dis=subprocess.run(['objdump','-d','--no-show-raw-insn','-M','intel','--start-address',hex(lo),'--stop-address',hex(hi),binp],capture_output=True,text=True).stdout.splitlines()
rows=[]
for l in dis:
    m=re.match(r'\s*([0-9a-f]+):\s+(.*)',l)
    if m: a=int(m.group(1),16); rows.append((a,m.group(2),h.get(a,0)))
import json
json.dump(rows,open(sys.argv[5] if len(sys.argv)>5 else '/dev/null','w')) if len(sys.argv)>5 else None
top=sorted(range(len(rows)),key=lambda i:-rows[i][2])[:topn]
for i in sorted(top):
    for j in range(max(0,i-3),i+1):
        print(f'{rows[j][2]:5d} {rows[j][0]:x}: {rows[j][1]}')
    print('  ...')
