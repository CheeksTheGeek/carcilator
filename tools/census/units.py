import re,collections,pickle,sys
M=sys.argv[1]
L=open(M,errors='replace').read().split('\n')
fre=re.compile(r'^(?:pub(?:\(crate\))? )?(?:unsafe )?(?:const )?fn (\w+)')
ub=re.compile(r"'u\d+: \{")
dn=re.compile(r'\d+')
# unit id per line: (fn, shape hash, repeats in fn)
fn=None; units=[]  # list of (fn,start,end,shape)
cur=None
def close(end):
    global cur
    if cur: units.append((cur[0],cur[1],end,cur[2]))
    cur=None
lines_unit={}
shape=[]
for i,l in enumerate(L,1):
    m=fre.match(l)
    if m:
        close(i-1); fn=m.group(1); cur=None
        if ub.search(l): pass
    if fn and re.match(r'(dc|crun|ccm|dw)\d*$',fn):
        if ub.search(l):
            close(i-1); cur=[fn,i,[]]
        if cur: cur[2].append(dn.sub('#',l))
close(len(L))
cnt=collections.Counter((u[0],hash(tuple(u[3]))) for u in units)
rep={}
for fn,s,e,sh in units:
    n=cnt[(fn,hash(tuple(sh)))]
    for ln in range(s,e+1): rep[ln]=(n,len(sh))
pickle.dump(rep,open(sys.argv[2],'wb'))
tot=sum(e-s+1 for fn,s,e,sh in units); rr=sum(e-s+1 for fn,s,e,sh in units if cnt[(fn,hash(tuple(sh)))]>=4)
print('unit lines',tot,'in shapes repeated>=4x in the same function',rr)
