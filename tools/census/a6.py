import pickle,re,collections,sys,bisect
M='/mnt/ssd/carc-lanes/v8-codesz/rm/dbg/BlackParrot/1x1/nat/.Vsim_rsn/c/n_top/src/main.rs'
L=open(M,errors='replace').read().split('\n')
fre=re.compile(r'^(?:pub(?:\(crate\) )?)?(?:unsafe )?fn (\w+)')
ub=re.compile(r"'u\d+: \{")
dn=re.compile(r'(?<![A-Za-z_])\d+')
dn2=re.compile(r'0x[0-9a-f]+')
def norm(l): return dn.sub('#',dn2.sub('C',re.sub(r'\b[a-z]+\d+\b',lambda m:re.sub(r'\d+','#',m.group(0)),l)))
starts=[];tmpl=[]
fn=None;cur=None;buf=[]
unit_of={}  # line -> template idx
tid={};tl=[]
def close(end):
    global cur,buf
    if cur is not None:
        t='\n'.join(buf)
        if t not in tid: tid[t]=len(tl); tl.append(t)
        for ln in range(cur,end+1): unit_of[ln]=tid[t]
    cur=None;buf=[]
for i,l in enumerate(L,1):
    m=fre.match(l)
    if m:
        close(i-1); fn=m.group(1)
    if fn and re.match(r'(dc|crun|ccm)\d*$',fn):
        if ub.search(l): close(i-1); cur=i; buf=[]
        if cur is not None: buf.append(norm(l)[:300])
close(len(L))
o=pickle.load(open(sys.argv[1],'rb')); W=int(sys.argv[2])
agg=collections.Counter(); cnt=collections.Counter()
tot=0
for a,r,fr in o:
    tot+=W
    ln=None
    for f,p,l,c in fr:
        if p.endswith('main.rs') and l not in('0','?'): ln=int(l); break
    if ln is None: continue
    t=unit_of.get(ln)
    if t is None: continue
    agg[t]+=W
# instances count per template
inst=collections.Counter()
for ln,t in unit_of.items(): pass
cntu=collections.Counter(); seen=set()
# count unit instances: lines that start a unit
for i,l in enumerate(L,1):
    if i in unit_of and ub.search(l): cntu[unit_of[i]]+=1
print('executed bytes',tot,'in templated units',sum(agg.values()))
for t,b in agg.most_common(int(sys.argv[3])):
    print('--- %d bytes (%.1f%%) in %d instances (%d B/instance executed)'%(b,100*b/tot,cntu[t],b//max(1,cntu[t])))
    print(tl[t][:700])
