import sys,re,collections,hashlib
txt=open(sys.argv[1]).read()
blocks=txt.split('\n\n')
shapes=collections.Counter(); sz={}
tot=0;n=0
for b in blocks:
    m=re.search(r'fn (u\d+_\d+)\(',b)
    if not m: continue
    body=b[b.index('{'):]
    norm=re.sub(r's\.v\d+','s.vF',body)
    norm2=re.sub(r'0x[0-9a-f]+','C',norm)
    norm2=re.sub(r'\b\d+\b','N',norm2)
    h=hashlib.md5(norm.encode()).hexdigest()
    h2=hashlib.md5(norm2.encode()).hexdigest()
    shapes[(h,h2)]+=1; sz[(h,h2)]=len(b); tot+=len(b); n+=1
print("units",n,"bytes",tot)
h1=set(k[0] for k in shapes); h2=set(k[1] for k in shapes)
print("distinct shapes (fields normalized, consts exact):",len(h1))
print("distinct shapes (consts normalized too):",len(h2))
u=sum(sz[k] for k in shapes) 
print("bytes of one copy of each exact-const shape:",sum(sz[k] for k in {k[0]:k for k in shapes}.values()))
print("bytes of one copy of each const-norm shape:",sum(sz[k] for k in {k[1]:k for k in shapes}.values()))
