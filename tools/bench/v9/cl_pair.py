#!/usr/bin/env python3
# v9/cl_pair.py <l4.map> <ts.map> <l4.counts> <ts.counts> <sym1.json> <sym2.json> <instr1 G> <instr2 G>: pair the clusters of two builds by the variables they write (majority vote, >= 70 % both ways),
# and print the instructions per run of each paired cluster (IBS samples of every frame named dc<N> / dc<N>_x over the CARC_PROF_CL run counts). lane v9-dcfast
import json,re,collections,sys
m1,m2,c1,c2,j1,j2,i1,i2=sys.argv[1:9]; i1=float(i1)*1e9; i2=float(i2)*1e9
def load_counts(f):
    r={}
    for l in open(f):
        p=l.split()
        if len(p)==3: r[int(p[0])]=(int(p[1]),int(p[2]))
    return r
def load_map(f):
    r={}
    for l in open(f):
        m=re.match(r'c (\d+) steps (\d+)-(\d+) (.*)',l.strip())
        if not m: continue
        rest=m.group(4); i=rest.find(' w')
        r[int(m.group(1))]=(int(m.group(2)),int(m.group(3)),tuple(rest[:i].split()),tuple(rest[i+2:].split()))
    return r
A=load_map(m1); B=load_map(m2); ca=load_counts(c1); cb=load_counts(c2)
vB={}
for d,v in B.items():
    for w in v[3]: vB.setdefault(w,[]).append(d)
pairs=[]
for c,v in A.items():
    cnt=collections.Counter()
    for w in v[3]:
        for d in vB.get(w,[]): cnt[d]+=1
    if not cnt or not v[3]: continue
    d,n=cnt.most_common(1)[0]
    if n>=0.7*len(v[3]) and n>=0.7*len(B[d][3]): pairs.append((c,d))
dd=collections.Counter(d for c,d in pairs); pairs=[(c,d) for c,d in pairs if dd[d]==1]
def agg(jf):
    j=json.load(open(jf)); R=re.compile(r'(dc\d+_x|dc\d+)$'); c=collections.Counter(); cx=collections.Counter()
    for n,frs in j['rows']:
        seen={R.search(f[0].strip()).group(1) for f in frs if R.search(f[0].strip())}
        for s in seen: (cx if s.endswith('_x') else c)[int(re.match(r'dc(\d+)',s).group(1))]+=n
    return c,cx,j['total']
a,ax,ta=agg(j1); b,bx,tb=agg(j2); ia=i1/ta; ib=i2/tb
rows=[]
for c,d in pairs:
    ra=ca[c][0]; rb=cb[d][0]
    if ra<50000: continue
    rows.append((c,d,ra,ca[c][1]/ra,a[c]*ia/ra,ax[c]*ia/ra,b[d]*ib/rb))
rows.sort(key=lambda r:-r[2])
runs=sum(r[2] for r in rows)
print(len(pairs),'pairs;',len(rows),'with >= 50k runs =',runs/1e6,'M runs')
print('build1 dc %.2f G (%.0f/run), dc_x %.2f G; build2 dc %.2f G (%.0f/run)'%(sum(r[2]*r[4] for r in rows)/1e9,sum(r[2]*r[4] for r in rows)/runs,sum(r[2]*r[5] for r in rows)/1e9,sum(r[2]*r[6] for r in rows)/1e9,sum(r[2]*r[6] for r in rows)/runs))
for r in rows[:12]: print('c%d/d%d runs=%d changed=%.2f build1=%.0f/run (+slow %.0f) build2=%.0f/run'%r)
