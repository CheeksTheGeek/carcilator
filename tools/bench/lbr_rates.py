#!/usr/bin/env python3
# lbr_rates.py <granules.pkl> <main.rs> [evaluations]: executed bytes split by how often per evaluation they run (>= 0.1 or < 0.1), by class and construct (visits x period / 15 / evaluations).
# lane v9-xfoot, docs/spikes/v9-xfoot.md
import sys,re,pickle,collections
import numpy as np
pkl,mainrs=sys.argv[1],sys.argv[2]; EV=float(sys.argv[3]) if len(sys.argv)>3 else 98352
sys.argv=['x',pkl,mainrs]
src=open(__import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)),'lbr_classes.py')).read().split("tab=collections.defaultdict")[0]
exec(src)
bk=[(0.1,1e9,'>=0.1'),(0,0.1,'<0.1')]
tab={b[2]:collections.defaultdict(collections.Counter) for b in bk}; tot={b[2]:collections.Counter() for b in bk}
for g,v,frs in rows:
    if not frs: continue
    rate=v*10007/15.0/EV
    o=nm(frs[-1][0]); c=sclass(o)
    if c.startswith('other:'): c='other'
    k=re.sub(r'^std:.*','std',construct(frs))
    for lo,hi,n in bk:
        if lo<=rate<hi: tab[n][c][k]+=16; tot[n][c]+=16
for n in tab:
    print('== rate',n,'total %.0f KB'%(sum(tot[n].values())/1024))
    for c,t in tot[n].most_common(8):
        print('  %-11s %6.1f KB  '%(c,t/1024),' '.join('%s=%.0f'%(k[:14],v/1024) for k,v in tab[n][c].most_common(6)))
