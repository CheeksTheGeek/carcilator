import subprocess,collections,sys,re
# hot.py <data> <exe> <symbol-substring> [N]
data,exe,sub=sys.argv[1:4]; N=int(sys.argv[4]) if len(sys.argv)>4 else 25
syms={}
for l in subprocess.run(['nm',exe],capture_output=True,text=True).stdout.split('\n'):
    p=l.split()
    if len(p)==3 and sub in p[2]: syms[p[2]]=int(p[0],16)
txt=subprocess.run(['perf','script','-i',data,'-G','-F','ip,sym,symoff'],capture_output=True,text=True).stdout
c=collections.Counter()
for l in txt.split('\n'):
    m=re.match(r'\s*\w+ (\S+)\+0x([0-9a-f]+)',l)
    if m and sub in m.group(1) and m.group(1) in syms: c[syms[m.group(1)]+int(m.group(2),16)]+=1
addrs=['%x'%a for a in c]
out=subprocess.run(['addr2line','-e',exe]+addrs,capture_output=True,text=True).stdout.split('\n')
lines=collections.Counter()
for (a,n),l in zip(c.items(),out): lines[l.split('/')[-1]]+=n
tot=sum(c.values()); print('samples',tot)
for l,n in lines.most_common(N): print(f'{100*n/tot:5.1f}% {l}')
