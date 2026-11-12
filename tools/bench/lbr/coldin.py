import sys,re,subprocess,collections,pickle,array
# usage: coldin.py perf.data binary out.pkl [hotthr=64]: unexecuted instructions inside hot (>=thr hits) 64B lines of dw/dc functions, symbolized
data,binp,out=sys.argv[1:4]; thr=int(sys.argv[4]) if len(sys.argv)>4 else 64
p=subprocess.Popen(['perf','script','-i',data,'--show-mmap-events','-F','brstack'],stdout=subprocess.PIPE,text=True)
base=None; rng=collections.Counter()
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
        if e>=s and e-s<4096: rng[(s-base,e-base)]+=1
N=1<<25
h=array.array('I',[0])*N
for (s,e),c in rng.items():
    if 0<=s<N and e<N:
        for a in range(s,e+1): h[a]+=c
dis=subprocess.run(['objdump','-d','-j','.text',binp],capture_output=True,text=True).stdout
ins=[]; cur=None
for l in dis.splitlines():
    m=re.match(r'([0-9a-f]+) <(.*)>:',l)
    if m: cur=m.group(2); continue
    m=re.match(r'\s+([0-9a-f]+):\t((?:[0-9a-f]{2} )+)',l)
    if m and cur and re.search(r'(dw\d+|dc\d+)$',cur):
        a=int(m.group(1),16); ins.append((a,len(m.group(2).split()),cur))
hotline={}
def lh(a):
    k=a>>6
    if k not in hotline: hotline[k]=max(h[k<<6:(k<<6)+64])>=thr
    return hotline[k]
tot_hot=0; ex=0; un=[]
for a,s,f in ins:
    if lh(a):
        tot_hot+=s
        if h[a]>0: ex+=s
        else: un.append((a,s,f))
print('insn bytes in hot lines of dw/dc',tot_hot,'executed',ex,'unexecuted',sum(s for _,s,_ in un))
inp='\n'.join('0x%x'%a for a,_,_ in un)+'\n'
r=subprocess.run(['/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer','--inlines','--no-demangle','--functions=linkage','-e',binp],input=inp,capture_output=True,text=True)
blocks=r.stdout.split('\n\n'); res=[]
for (a,sz,f),b in zip(un,blocks):
    ls=b.strip().split('\n'); frames=[]
    for i in range(0,len(ls)-1,2):
        fn=ls[i]; loc=ls[i+1]; mm=re.match(r'(.*):(\d+):(\d+)$',loc)
        frames.append((fn,int(mm.group(2)) if mm else 0,int(mm.group(3)) if mm else 0))
    res.append((a,sz,frames))
pickle.dump(res,open(out,'wb'))
