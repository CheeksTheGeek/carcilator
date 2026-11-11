import re,sys,collections
f=open(sys.argv[1]).read().split('\n')
# bodies
bodies={}
cur=None
for l in f:
    m=re.match(r'  body(\d+): entry',l)
    if m: cur=int(m.group(1)); bodies[cur]=[]; continue
    if cur is not None and l.startswith('    '): bodies[cur].append(l.strip())
    elif l.startswith('  ') and not l.startswith('    '): cur=None if not l.startswith('  body') else cur
procs=[]
for l in f:
    m=re.match(r'  p(\d+) (\w+) sens=(\S+) body=body(\d+)',l)
    if m: procs.append((int(m.group(1)),m.group(2),m.group(3),int(m.group(4))))
print(len(procs),'procs')
c=collections.Counter(); ex={}
for p,k,s,b in procs:
    if k!='ContAssign': c[k]+=1; continue
    t='\n'.join(bodies[b])
    t=re.sub(r'%\d+','%',t); t=re.sub(r'\bv\d+','v',t); t=re.sub(r'\bt\d+','t',t); t=re.sub(r"'s?h[0-9a-f]+","'hC",t); t=re.sub(r'\bbb\d+','bb',t)
    t=re.sub(r'\d+','N',t)
    c[t]+=1; ex.setdefault(t,b)
tot=sum(c.values())
for t,k in c.most_common(int(sys.argv[2])):
    print('=====',k,'%.1f%%'%(100*k/tot),'ex body',ex.get(t)); print(t)
