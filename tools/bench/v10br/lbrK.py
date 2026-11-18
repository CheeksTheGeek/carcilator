import sys,pickle,collections,re
pk,dis=sys.argv[1],sys.argv[2]
tot,mis=pickle.load(open(pk,'rb'))
info={}
for l in open(dis):
    a,fn,ins=l.rstrip('\n').split('\t',2)
    info[int(a,16)]=(fn,ins.strip())
def fclass(fn):
    n=re.sub(r'^<_RN.*?\d+(?=[a-z_A-Z])','',fn.strip('<>:'))
    n=fn.strip('<>:')
    m=re.search(r'(\d+)([A-Za-z_][A-Za-z0-9_]*)$',n)
    s=m.group(2) if m else n
    s=re.sub(r'\d+','N',s)
    return s
def kind(ins):
    m=ins.split()[0] if ins else '?'
    if m.startswith('j'):
        if '*' in ins: return 'indirect-jmp'
        return 'jmp' if m=='jmp' else 'jcc'
    if m.startswith('call'): return 'indirect-call' if '*' in ins else 'call'
    if m.startswith('ret'): return 'ret'
    return m
ck=collections.Counter(); cc=collections.Counter(); ct=collections.Counter()
for a,n in mis.items():
    fn,ins=info.get(a,('?','?'))
    ck[kind(ins)]+=n; cc[fclass(fn)]+=n
print('by kind',ck.most_common())
print('by class',cc.most_common(25))
# per class, jcc dominant
