import subprocess,collections,sys,re
# cat.py <data> <exe> <srcfile> <sym-substring>
data,exe,src,sub=sys.argv[1:5]
L=open(src).read().split('\n')
syms={}
for l in subprocess.run(['nm',exe],capture_output=True,text=True).stdout.split('\n'):
    p=l.split()
    if len(p)==3 and sub in p[2]: syms[p[2]]=int(p[0],16)
txt=subprocess.run(['perf','script','-i',data,'-G','-F','ip,sym,symoff'],capture_output=True,text=True).stdout
c=collections.Counter()
for l in txt.split('\n'):
    m=re.match(r'\s*\w+ (\S+)\+0x([0-9a-f]+)',l)
    if m and m.group(1) in syms: c[syms[m.group(1)]+int(m.group(2),16)]+=1
addrs=['%x'%a for a in c]
out=subprocess.run(['addr2line','-e',exe]+addrs,capture_output=True,text=True).stdout.split('\n')
cat=collections.Counter(); tot=0
for (a,n),l in zip(c.items(),out):
    tot+=n
    m=re.search(r'main.rs:(\d+)',l)
    if not m: cat['?']+=n; continue
    t=L[int(m.group(1))-1].strip()
    if t.startswith('if s.cm['): k='comb-unit guard+body'
    elif re.match(r'if s\.g\d+\.v\d+ != s\.g\d+\.ip',t): k='input-change detect'
    elif t.startswith('moved ='): k='trigger/moved eval'
    elif t.startswith('if !(g0'): k='group-any test'
    elif re.match(r's\.g\d+\.n\d+ = ',t): k='nba stage'
    elif 'dm[' in t and 'cm[' not in t: k='dm'
    else: k=t[:60]
    cat[k]+=n
print('samples',tot)
for k,n in cat.most_common(14): print(f'{100*n/tot:5.1f}% {k}')
