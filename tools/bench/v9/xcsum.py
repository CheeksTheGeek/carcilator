import re,sys,collections
O=sys.argv[1]; tot=None; vs=[]
for l in open(O,errors='replace'):
    if l.startswith('XCSUM'): tot=int(re.search(r'samples=(\d+)',l).group(1)); mp=re.search(r'mean_population=([\d.]+)',l).group(1)
    elif l.startswith('XCVAR'):
        m=re.match(r'XCVAR set=(\d+) on=(\d+) off=(\d+) first=(\d+) last=(\d+) name=(.*)',l)
        if m: vs.append((int(m.group(1)),int(m.group(2)),int(m.group(3)),m.group(6).strip()))
n=len(vs)
pers=[v for v in vs if v[0]>=0.95*tot and v[1]+v[2]<=2]
tran=[v for v in vs if v[1]+v[2]>2]
rest=n-len(pers)-len(tran)
print(f"samples={tot} mean_pop={mp} vars_ever_X={n} persistent(>=95% set, <=2 flips)={len(pers)} flipping(>2 turns)={len(tran)} other={rest}; sum turns on+off={sum(v[1]+v[2] for v in vs)}")
c=collections.Counter(re.sub(r'\d+','#',v[3].split('.')[0].split('[')[0]) for v in pers)
print("persistent by first-name token:", c.most_common(8))
top=sorted(vs,key=lambda v:-(v[1]+v[2]))[:5]
print("most flipping:", [(v[3],v[1]+v[2]) for v in top])
