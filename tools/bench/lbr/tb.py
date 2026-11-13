import sys,re,subprocess,collections,pickle
# usage: tb.py perf.data binary out.pkl : taken-branch records (from addr) with counts, symbolized
data,binp,out=sys.argv[1:4]
p=subprocess.Popen(['perf','script','-i',data,'--show-mmap-events','-F','brstack'],stdout=subprocess.PIPE,text=True)
base=None; br=collections.Counter()
for l in p.stdout:
    if 'PERF_RECORD_MMAP2' in l:
        if 'r-xp' in l and 'n_top' in l.split(']:')[-1]:
            m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); base=int(m.group(1),16)-int(m.group(2),16)-0x200000
        continue
    for e in l.split():
        f=e.split('/')
        try: br[(int(f[0],16)-base,int(f[1],16)-base)]+=1
        except: pass
tot=sum(br.values()); print('branch records',tot,'unique',len(br))
srcs=sorted(set(a for a,_ in br if 0<a<(1<<25)))
inp='\n'.join('0x%x'%a for a in srcs)+'\n'
r=subprocess.run(['/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer','--inlines','--no-demangle','--functions=linkage','-e',binp],input=inp,capture_output=True,text=True)
blocks=r.stdout.split('\n\n'); sym={}
for a,b in zip(srcs,blocks):
    ls=b.strip().split('\n'); frames=[]
    for i in range(0,len(ls)-1,2):
        fn=ls[i]; loc=ls[i+1]; mm=re.match(r'(.*):(\d+):(\d+)$',loc)
        frames.append((fn,int(mm.group(2)) if mm else 0,int(mm.group(3)) if mm else 0))
    sym[a]=frames
pickle.dump((br,sym),open(out,'wb'))
