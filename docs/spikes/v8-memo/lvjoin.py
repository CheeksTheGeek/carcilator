import re,collections,sys
build,run=sys.argv[1],sys.argv[2]
cl={}
for l in open(build):
    m=re.match(r'LVCL (\d+) (\d+) cluster (\d+) steps (\d+) ext (\d+) extra (\d+)',l)
    if m: cl[(m[1],m[2])]=tuple(map(int,m.groups()[2:]))
agg=collections.defaultdict(lambda:[0,0,0,0])
for l in open(run):
    m=re.match(r'LVPROF (\d+) (\d+) (\d+) (\d+) terms (\d+) values (\d+)',l)
    if not m: continue
    c=cl.get((m[1],m[2]))
    if not c: continue
    e=c[3]; b=e if e<4 else (4 if e<10 else (10 if e<40 else 40))
    a=agg[b]; a[0]+=1;a[1]+=int(m[3]);a[2]+=int(m[4]);a[3]+=int(m[3])*int(m[6])
for k in sorted(agg):
    n,c,r,_=agg[k]; print("extra>=%d"%k,"units",n,"calls",c,"runs",r,"skip %.2f"%(1-r/c))
