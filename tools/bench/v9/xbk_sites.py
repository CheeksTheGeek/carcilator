import pickle, re, collections, sys
R=pickle.load(open('dbg.pkl','rb'))
sym=open('sym.txt').read().split('\n\n')
rows=[(r,[x for x in s.strip('\n').split('\n') if x] or ['??']) for r,s in zip(R,sym)]
base='/mnt/ssd/carc-lanes/v9-xbk/b/dbg/Vortex/mini/nat/.Vsim_rsn/c/'
cache={}
def lines(p):
    if p not in cache: cache[p]=open(p,errors='replace').read().split('\n')
    return cache[p]
def fcls(f):
    m=re.match(r'(?:.*::)?([a-z_]+?)\d*(_[a-z]+)?$',f)
    return re.sub(r'\d+','N',f.split('::')[-1])[:24]
sites=collections.defaultdict(int); site_f=collections.defaultdict(collections.Counter)
tot=0
for r,fr in rows:
    s=r[2]; tot+=s
    gen=[x for x in fr if x.startswith(base)]
    if not gen: continue
    p,ln,col=gen[0].rsplit(':',2)
    if int(ln)==0: continue
    L=lines(p)[int(ln)-1]; co=int(col)
    snip=L[max(co-1,0):co+140] if len(L)>600 else L.strip()
    if re.search(sys.argv[1],snip):
        k=(p,ln,col if len(L)>600 else 0)
        sites[k]+=s; site_f[k][fcls(r[0])]+=s
bysh=collections.Counter(); byf=collections.Counter()
for k,b in sites.items():
    p,ln,col=k
    L=lines(p)[int(ln)-1]
    snip=(L[max(int(col)-1,0):int(col)+140] if int(col) else L.strip())
    sh=re.sub(r'\d+','N',snip)[:int(sys.argv[2])]
    bysh[sh]+=b
    for f,v in site_f[k].items(): byf[f]+=v
tt=sum(sites.values())
print('total KB',tt/1024)
for sh,b in bysh.most_common(int(sys.argv[3])): print('%6.1f KB  %s'%(b/1024,sh))
print('--- by function'); 
for f,b in byf.most_common(14): print('%6.1f KB %s'%(b/1024,f))
