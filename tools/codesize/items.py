import sys,re,collections
txt=open(sys.argv[1]).read()
blocks=txt.split('\n\n')
cat=collections.defaultdict(lambda:[0,0,0])
for b in blocks:
    lines=b.split('\n')
    h=[l for l in lines if not l.startswith('#[') and not l.startswith('//')]
    h=h[0] if h else ''
    m=re.match(r'(?:pub(?:\(crate\))? )?(?:unsafe )?(fn|struct|impl|const|static|enum|type|use|mod)\s+(\w+)',h)
    if m:
        k,n=m.groups()
        n=re.sub(r'\d+','N',n)
        key=k+' '+n
    else: key='other:'+h[:25]
    c=cat[key];c[0]+=len(b)+2;c[1]+=len(lines);c[2]+=1
tot=sum(v[0] for v in cat.values())
for k,v in sorted(cat.items(),key=lambda x:-x[1][0])[:int(sys.argv[2]) if len(sys.argv)>2 else 30]:
    print(f"{k:34s} bytes {v[0]:10d} {100*v[0]/tot:5.1f}% lines {v[1]:8d} items {v[2]}")
print(tot)
