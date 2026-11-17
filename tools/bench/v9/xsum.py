import re,sys,collections
f=sys.argv[1]
vars_={};runs=collections.defaultdict(list);outs={}
for l in open(f,errors='replace'):
    if l.startswith('XSVAR'):
        m=re.match(r'XSVAR addr=(\w+) name=(\S+) zero=(\d+) unknown=(\d+) zero_to_unknown=(\d+)',l)
        if m: vars_[m.group(1)]=m.group(2)
    elif l.startswith('XSRUN'):
        m=re.match(r'XSRUN unit=(\S+) vars=(\S*) runs=(\d+)',l)
        if m: runs[m.group(1)].append((m.group(2).split(',') if m.group(2) else [],int(m.group(3))))
    elif l.startswith('XSOUT'):
        m=re.match(r'XSOUT unit=(\S+) slow=(\d+) out_unknown=(\d+)',l)
        if m: outs[m.group(1)]=(int(m.group(2)),int(m.group(3)))
tot=sum(n for u in runs for s,n in runs[u] if s); known=0
byvar=collections.Counter(); byvar_known=collections.Counter()
for u,l in runs.items():
    o=outs.get(u)
    slow=sum(n for s,n in l if s)
    kf = 1-(o[1]/o[0]) if o and o[0] else 0
    known+=slow*kf
    for s,n in l:
        for a in s:
            byvar[vars_.get(a,a)]+=n/len(s)
            byvar_known[vars_.get(a,a)]+=n/len(s)*kf
print("slow unit runs",tot,"est known-out",int(known))
def norm(n): return re.sub(r'\d+','#',n)
g=collections.Counter(); gk=collections.Counter()
for v,n in byvar.items(): g[norm(v)]+=n; gk[norm(v)]+=byvar_known[v]
for v,n in g.most_common(int(sys.argv[2]) if len(sys.argv)>2 else 40): print(f"{n/1e6:8.2f}M known~{gk[v]/1e6:7.2f}M  {v}")
