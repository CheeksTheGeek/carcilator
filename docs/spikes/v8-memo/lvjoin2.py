import re,collections,sys
build,run=sys.argv[1],sys.argv[2]
cl={}
for l in open(build):
    m=re.match(r'LVCL (\d+) (\d+) cluster (\d+) steps (\d+) ext (\d+) extra (\d+) wr (\d+) wclk (\d+)',l)
    if m: cl[(m[1],m[2])]=tuple(map(int,m.groups()[2:]))
rows=[]
for l in open(run):
    m=re.match(r'LVPROF (\d+) (\d+) (\d+) (\d+) terms (\d+) values (\d+)',l)
    if not m: continue
    c=cl.get((m[1],m[2]))
    if not c: continue
    rows.append((int(m[3]),int(m[4]),int(m[5]),int(m[6]),c))
# group by (wr, wclk==wr)
agg=collections.defaultdict(lambda:[0,0,0])
for calls,runs,t,v,c in rows:
    wr,wclk=c[4],c[5]
    k=("wr=%s"%(wr if wr<4 else "4+"), "allclk" if wclk==wr else ("someclk" if wclk else "noclk"))
    a=agg[k];a[0]+=1;a[1]+=calls;a[2]+=runs
for k in sorted(agg):
    n,c,r=agg[k]; print(k,"units",n,"calls",c,"runs",r,"skip %.2f"%(1-r/max(c,1)))
