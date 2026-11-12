import sys,re,subprocess,collections,json,pickle
# usage: execmap.py perf.data binary out.pkl : executed instructions (addr,size) with inline frames
data,binp,out=sys.argv[1:4]
p=subprocess.Popen(['perf','script','-i',data,'--show-mmap-events','-F','brstack'],stdout=subprocess.PIPE,text=True)
base=None; rng=set()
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
        if e>=s and e-s<4096: rng.add((s-base,e-base))
cov=bytearray(1<<25)
for s,e in rng:
    if 0<=s<(1<<25) and e<(1<<25): cov[s:e+1]=b'\x01'*(e-s+1)
dis=subprocess.run(['objdump','-d','-j','.text','-j','.carc_cold',binp],capture_output=True,text=True).stdout
ins=[]
for l in dis.splitlines():
    m=re.match(r'\s+([0-9a-f]+):\t((?:[0-9a-f]{2} )+)',l)
    if m:
        a=int(m.group(1),16)
        if a<(1<<25) and cov[a]: ins.append((a,len(m.group(2).split())))
        # continuation lines have only bytes
    else:
        m=re.match(r'\s+([0-9a-f]+):\t((?:[0-9a-f]{2} ?)+)$',l)
print('executed insns',len(ins),'bytes',sum(s for _,s in ins))
inp='\n'.join('0x%x'%a for a,_ in ins)+'\n'
r=subprocess.run(['/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer','--inlines','--no-demangle','--functions=linkage','-e',binp],input=inp,capture_output=True,text=True)
blocks=r.stdout.split('\n\n')
res=[]
for (a,sz),b in zip(ins,blocks):
    ls=b.strip().split('\n'); frames=[]
    for i in range(0,len(ls)-1,2):
        fn=ls[i]; loc=ls[i+1]; m=re.match(r'(.*):(\d+):(\d+)$',loc)
        frames.append((fn,int(m.group(2)) if m else 0,int(m.group(3)) if m else 0))
    res.append((a,sz,frames))
pickle.dump(res,open(out,'wb'))
print('done',len(res))
