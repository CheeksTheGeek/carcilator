#!/usr/bin/env python3
# perf_symb.py <perf.data> <binary> <out.json>: per-ip sample histogram of a perf record (or `perf record -a -C <cpu> -e ibs_op/cnt_ctl=1/`: ops without skid;
# `ibs_op//`: cycles) symbolized with llvm-symbolizer inline frames; the binary must be a line-tables build (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`).
# lane v9-xdcx; scratch tool, see docs/spikes/v9-xdcx.md
import subprocess,sys,collections,json,re
data,binp,out=sys.argv[1:4]
txt=subprocess.run(['perf','script','-i',data,'--show-mmap-events','-F','ip'],capture_output=True,text=True).stdout
start=None; ips=collections.Counter()
for l in txt.splitlines():
    if 'PERF_RECORD_MMAP2' in l and binp.split('/')[-1] in l and 'r-xp' in l:
        m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); start=int(m.group(1),16); pgoff=int(m.group(2),16)
    elif l.strip() and 'PERF_RECORD' not in l:
        try: ips[int(l.strip(),16)]+=1
        except: pass
TOT=sum(ips.values())
# vaddr - fileoffset of the text segment (0x1000 for the default link, 0x200000 with `-C relro-level=partial`): read from the program headers
VB=0x1000
for l in subprocess.run(['readelf','-lW',binp],capture_output=True,text=True).stdout.splitlines():
    f=l.split()
    if len(f)>=8 and f[0]=='LOAD' and ' R E' in l:
        VB=int(f[2],16)-int(f[1],16); break
lo,hi=start,start+0x4000000
addrs={}
for ip,c in ips.items():
    if lo<=ip<hi: addrs[ip-start+pgoff+VB]=c
inp='\n'.join('0x%x'%a for a in addrs)+'\n'
r=subprocess.run(['/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer','--inlines','--no-demangle','--functions=linkage','-e',binp],input=inp,capture_output=True,text=True)
blocks=r.stdout.split('\n\n')
res=[]
for (a,c),b in zip(addrs.items(),blocks):
    ls=b.strip().split('\n'); frames=[]
    for i in range(0,len(ls)-1,2):
        fn=ls[i]; loc=ls[i+1]; m=re.match(r'(.*):(\d+):(\d+)$',loc)
        frames.append((fn,int(m.group(2)) if m else 0,int(m.group(3)) if m else 0,m.group(1) if m else ''))
    res.append([c,frames])
json.dump({'total':TOT,'inbin':sum(addrs.values()),'rows':res},open(out,'w'))
print('total samples',TOT,'in binary',sum(addrs.values()),'unique',len(addrs))
