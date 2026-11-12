#!/usr/bin/env python3
# lbr_classes.py <granules.pkl> <main.rs>: executed bytes by (outer symbol class, construct of the generated source: unit logic, marks, snapshots, flags, guards, runtime inline frames). Pipe through `head`: it prints every symbol class.
# lane v9-xfoot, docs/spikes/v9-xfoot.md
# lcls2.py <pkl> <main.rs>: table of executed bytes by (outer symbol class, construct)
import sys,re,pickle,collections
rows=pickle.load(open(sys.argv[1],'rb')); L=open(sys.argv[2],errors='replace').read().split('\n')
def nm(sym):
    sym=sym.strip()
    if not sym.startswith('_R'): return sym
    for i in range(len(sym)-1,0,-1):
        m=re.match(r'(\d+)([A-Za-z_][A-Za-z0-9_]*)$',sym[i:])
        if m and len(m.group(2))==int(m.group(1)): return m.group(2)
    return sym
def sclass(o):
    if re.fullmatch(r'dc\d+_x',o): return 'dc_x'
    if re.fullmatch(r'dc\d+',o): return 'dc'
    for k in ('dw','crun','ccm'):
        if re.fullmatch(k+r'\d+',o): return k
    if o.startswith('static_eval'): return 'static_eval'
    if re.fullmatch(r'u\d+_\d+_s',o): return 'u0_s'
    if re.fullmatch(r'u\d+_\d+_f',o): return 'u0_f'
    if re.fullmatch(r'u\d+_\d+',o): return 'u0_wrap'
    return 'other:'+o[:20]
PATS=[('snap',r'track::snap'),('diff',r'track::diff'),('xbc',r'\bxbc\('),('guard',r'quad::xl\('),('xcall',r'dc\d+_x\('),
 ('flagacc',r'\bf\d+ \|= '),('mark',r'wrapping_neg|s\.(dm|cm)\['),('flaginit',r'let mut f\d+ = false'),('ox',r'xld\(|let mut ox|xne\('),('ne',r'ne_all|ne_range'),('rm',r'if rm\d+'),
 ('unitcall',r'\bu\d+_\d+\(s\)')]
def construct(frs):
    names=[nm(f[0]) for f in frs]
    for f,n in zip(frs,names):
        if 'track.rs' in f[1]: return 'rt:track(snap/diff/ne)'
    for f,n in zip(frs,names):
        if 'quad.rs' in f[1]: return 'rt:quad(xl/xld/xne/xbc..)'
    for f,n in zip(frs,names):
        if 'qp.rs' in f[1]: return 'rt:qp plane arith'
    mf=None
    for f in frs:
        if f[1].endswith('main.rs'): mf=f; break
    if mf is None:
        f0=frs[0][1].split('/')[-1] if frs else '?'
        return 'std:'+f0
    ln,col=mf[2],mf[3]
    if ln<=0 or ln>len(L): return 'noline'
    t=L[ln-1]
    if len(t)>400:
        best=None;bi=-1
        s0=t[:col+30]
        for k,rx in PATS:
            for m in re.finditer(rx,s0):
                if m.start()>bi: bi=m.start(); best=k
        return 'hdr:'+(best or 'other')
    ts=t.strip()
    if ts.startswith('s.dm[') or ts.startswith('s.cm['): return 'hdr:mark'
    return 'unit logic'
tab=collections.defaultdict(collections.Counter); tot=collections.Counter()
for g,v,frs in rows:
    if not frs: continue
    o=nm(frs[-1][0]); c=sclass(o)
    k=construct(frs)
    tab[c][k]+=16; tot[c]+=16
print('executed KB total %.0f'%(sum(tot.values())/1024))
for c,t in tot.most_common():
    print('%-14s %8.1f KB'%(c,t/1024))
    for k,v in tab[c].most_common(12): print('     %-30s %8.1f KB %5.1f%%'%(k,v/1024,100*v/t))
