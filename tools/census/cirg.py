import re,sys,collections
f=open(sys.argv[1]).read().split('\n')
bodies={};cur=None
for l in f:
    m=re.match(r'  body(\d+): entry',l)
    if m: cur=int(m.group(1)); bodies[cur]=[]; continue
    if cur is not None and l.startswith('    '): bodies[cur].append(l.strip())
    elif l.startswith('  ') and not l.startswith('    '): cur=None
procs=[]
for l in f:
    m=re.match(r'  p(\d+) (\w+) sens=(\S+) body=body(\d+)',l)
    if m: procs.append((int(m.group(1)),m.group(2),int(m.group(4))))
G=[];R=[]
reads=collections.Counter(); writes=collections.defaultdict(list)
def parse(b):
    vals={}
    ls=bodies[b]
    out=[]
    for l in ls:
        m=re.match(r'%(\d+) : t\d+ = (.*)',l)
        if m: vals[m.group(1)]=m.group(2)
    return vals,ls
for p,k,b in procs:
    if k!='ContAssign': continue
    vals,ls=parse(b)
    w=[l for l in ls if l.startswith('write')]
    if len(w)!=1: continue
    m=re.match(r'write\[blocking\] v(\d+)\[%(\d+) \.\. (\d+)\], %(\d+)$',w[0])
    if not m: continue
    D=int(m.group(1)); lsb=vals[m.group(2)]; wd=int(m.group(3)); e=vals[m.group(4)]
    mm=re.match(r"const \d+'s?h([0-9a-f]+)",lsb)
    if not mm: continue
    lsb=int(mm.group(1),16)
    m2=re.match(r'extract %(\d+), %(\d+), (\d+)',e)
    if m2:
        s=vals[m2.group(1)]; o=vals[m2.group(2)]
        ms=re.match(r'read v(\d+)$',s); mo=re.match(r"const \d+'s?h([0-9a-f]+)",o)
        if ms and mo:
            G.append((p,D,lsb,wd,int(ms.group(1)),int(mo.group(1),16),int(m2.group(3)))); continue
    m3=re.match(r'redor %(\d+)',e)
    if m3:
        s=vals[m3.group(1)]; ms=re.match(r'read v(\d+)$',s)
        if ms: R.append((p,D,lsb,wd,int(ms.group(1)))); continue
print('gathers',len(G),'redors',len(R))
# reads count per var over all bodies (rough): count 'read vN' occurrences per body occurrence across procs
rd=collections.Counter()
for p,k,b in procs:
    seen=set()
    for l in bodies[b]:
        for m in re.finditer(r'read v(\d+)',l): seen.add(m.group(1))
        for m in re.finditer(r'\bv(\d+)\[%',l): pass
    for s in seen: rd[int(s)]+=1
rv={r[4] for r in R}
gd=collections.Counter(g[1] for g in G)
gv=set(gd)
inR=[g for g in G if g[1] in rv]
print('gathers into var read by a redor:',len(inR))
print('redor srcs that are gather dsts', sum(1 for r in R if r[4] in gv), 'of', len(R))
print('redor srcs with exactly 1 reader proc', sum(1 for r in R if rd[r[4]]==1))
# writer counts of redor source: all writes to that var gathers?
# dst-width histogram of gather dst vars
h=collections.Counter(); 
for v in rv: h[gd.get(v,0)]+=1
print('redor src var by #gather writers',sorted(h.items())[:15])
srcw=collections.Counter(g[4] for g in G)
print('distinct gather src vars',len(srcw))
# gather dst vars not read by redor: what readers? 
oth=[g for g in G if g[1] not in rv]
print('other gathers',len(oth)); 
dd=collections.Counter((g[1]) for g in oth); print('distinct dst',len(dd), 'readers dist', collections.Counter(min(rd[v],5) for v in dd))
print('--- gather group patterns (D,S) pairs')
grp=collections.defaultdict(list)
for g in G: grp[(g[1],g[4])].append((g[2],g[5],g[3],g[6]))
pat=collections.Counter(); runs=collections.Counter()
tot=0
for k,l in grp.items():
    l.sort()
    for a,b in zip(l,l[1:]):
        pat[(b[0]-a[0], b[1]-a[1], a[2], a[3])]+=1
    runs[min(len(l),20)]+=1
print(sorted(runs.items()))
for p,c in pat.most_common(25): print(p,c)
