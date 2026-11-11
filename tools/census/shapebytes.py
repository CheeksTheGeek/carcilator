import re,sys,pickle,collections,bisect
M,PK,W=sys.argv[1],sys.argv[2],int(sys.argv[3])
L=open(M,errors='replace').read().split('\n')
fre=re.compile(r'^(?:pub(?:\(crate\))? )?(?:unsafe )?(?:const )?fn (\w+)')
ub=re.compile(r"'u\d+: \{")
dn=re.compile(r'\d+')
units=[];cur=None;fn=None
def close(e):
    global cur
    if cur: units.append((cur[1],e,cur[0],'\n'.join(cur[2])))
    cur=None
for i,l in enumerate(L,1):
    m=fre.match(l)
    if m: close(i-1); fn=m.group(1)
    if fn and re.match(r'(dc|crun|ccm|dw)\d*$',fn):
        if ub.search(l): close(i-1); cur=[fn,i,[]]
        if cur: cur[2].append(dn.sub('#',l))
close(len(L))
starts=[u[0] for u in units]
o=pickle.load(open(PK,'rb'))
agg=collections.Counter(); ex={}; tot=0; inunit=0
for a,r,fr in o:
    tot+=W
    ln=None
    for f,p,l,c in fr:
        if p.endswith('main.rs') and l not in('?','0'): ln=int(l); break
    if ln is None: continue
    j=bisect.bisect_right(starts,ln)-1
    if j<0 or units[j][1]<ln: continue
    inunit+=W
    sh=units[j][3]
    agg[sh]+=W; ex.setdefault(sh,L[units[j][0]-1:units[j][0]+3])
print('total',tot,'in units',inunit)
cum=0
for sh,b in agg.most_common(int(sys.argv[4])):
    cum+=b
    print('=====',b,'%.1f%%'%(100*b/tot),'cum %.1f%%'%(100*cum/tot)); print(sh[:700])
