import sys,re,subprocess,collections,bisect
data,binp,mbase=sys.argv[1],sys.argv[2],int(sys.argv[3],16)
rl=subprocess.run(['readelf','-lW',binp],capture_output=True,text=True).stdout
for l in rl.splitlines():
    p=l.split()
    if p and p[0]=='LOAD' and 'E' in p[6:8]:
        T0=int(p[2],16); TSZ=int(p[5],16); FO=int(p[1],16)
mapoff=FO&~0xfff
v=lambda A:A-mbase+mapoff+(T0-FO)
nm=subprocess.run(['nm','-S','-n',binp],capture_output=True,text=True).stdout
S=[]
for l in nm.splitlines():
    p=l.split()
    if len(p)==4 and p[2] in 'tTwW': S.append((int(p[0],16),int(p[1],16),p[3]))
starts=[s[0] for s in S]
def fn(a):
    i=bisect.bisect_right(starts,a)-1
    if i>=0 and S[i][0]<=a<S[i][0]+S[i][1]: return i
    return -1
def kind(n):
    for k in ['crun','ccm','dc','dw','u0_']:
        if re.search(r'\d+'+k+r'\d',n): return k
    return 'other'
cnt=collections.Counter(); site=collections.Counter(); tot=0
pr=subprocess.Popen(['perf','script','-i',data,'-F','brstack'],stdout=subprocess.PIPE,text=True)
for line in pr.stdout:
    for e in line.split():
        a=e.split('/'); f=v(int(a[0],16)); t=v(int(a[1],16))
        fi=fn(f); ti=fn(t)
        tot+=1
        k=kind(S[fi][2]) if fi>=0 else 'none'
        if fi==ti and fi>=0:
            typ='fwd' if t>f else 'back'
        elif ti>=0 and S[ti][0]==t: typ='call/jmp-to-entry'
        else: typ='ret/other'
        cnt[(k,typ)]+=1
        if fi==ti and fi>=0 and k in('dc','crun'): site[(S[fi][2][-12:],f)]+=1
print('total edges',tot)
for k,c in sorted(cnt.items(),key=lambda x:-x[1])[:16]: print('%-6s %-18s %6.2f%%'%(k[0],k[1],100*c/tot))
print('top dc/crun intra-function jump sites (share of all edges)')
for (n,f),c in site.most_common(14):
    print('%5.2f%% %s +0x%x'%(100*c/tot,n,f-S[fn(f)][0]), subprocess.run(['objdump','-d','--no-show-raw-insn','--start-address=%d'%f,'--stop-address=%d'%(f+8),binp],capture_output=True,text=True).stdout.splitlines()[-1].strip()[:70])
