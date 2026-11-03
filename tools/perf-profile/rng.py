import subprocess,collections,sys,re
data,exe,src,sub=sys.argv[1:5]; B=int(sys.argv[5]) if len(sys.argv)>5 else 100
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
r=collections.Counter(); tot=0
for (a,n),l in zip(c.items(),out):
    tot+=n; m=re.search(r'main.rs:(\d+)',l)
    r[(int(m.group(1))//B*B) if m else -1]+=n
print('samples',tot)
for k,n in sorted(r.items()):
    if 100*n/tot>=1: print(f'{100*n/tot:5.1f}% lines {k}-{k+B}: {L[k+2][:90].strip() if k>0 else ""}')
