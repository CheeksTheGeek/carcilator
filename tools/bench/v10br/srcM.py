import sys,pickle,collections,re
# srcM.py <pkl> <addrs> <sym> <cdir> : mispredict sites -> generated-source line text
pk,addrs,sym,cdir=sys.argv[1:5]
tot,mis=pickle.load(open(pk,'rb'))
A=[int(x,16) for x in open(addrs).read().split()]
blocks=open(sym).read().split('\n\n')
assert len(blocks)>=len(A),(len(blocks),len(A))
srcs={}
def src(path):
    if path not in srcs:
        try: srcs[path]=open(path,errors='replace').read().split('\n')
        except Exception: srcs[path]=None
    return srcs[path]
agg=collections.Counter(); sites={}
for a,b in zip(A,blocks):
    L=b.strip('\n').split('\n')
    fr=[(L[i],L[i+1]) for i in range(0,len(L)-1,2)]
    gen=None
    for fn,loc in reversed(fr):   # innermost generated-source frame wins
        if '/.Vsim_rsn/c/' in loc or '/c/n_' in loc: gen=(fn,loc)
    inner=fr[0] if fr else ('?','?')
    if gen is None: key=('RT',inner[1].split('/')[-1].rsplit(':',2)[0]+':'+inner[0]); 
    else:
        m=re.match(r'(.*):(\d+):\d+',gen[1]); p,ln=m.group(1),int(m.group(2))
        s=src(p); txt=s[ln-1].strip() if s and ln-1<len(s) else '?'
        key=('GEN',gen[0],txt[:150],inner[1].split('/')[-1].rsplit(':',2)[0])
    agg[key]+=mis[a]
pickle.dump(agg,open(pk+'.agg','wb'))
T=sum(agg.values()); print(T)
for k,v in agg.most_common(int(sys.argv[5]) if len(sys.argv)>5 else 40): print(v,k)
