#!/usr/bin/env python3
# perf_kinds.py <sym.json> <main.rs> [instr total] [topN]: split the samples of perf_symb.py by symbol class (dw/dc/dc_x/_s/_f/crun) and the dc<N>_x samples by kind
# (unit entry test, fast bodies, unknown-plane snapshot and compare, output compare, ...) from the inline frames and the generated source text at the column.
import json,re,sys,collections
j=json.load(open(sys.argv[1])); src=sys.argv[2]; TOT=j['total']; INSTR=float(sys.argv[3]) if len(sys.argv)>3 else 4.515e9
def nm(sym):
    sym=sym.strip()
    if not sym.startswith('_R'): return sym
    for i in range(len(sym)-1,0,-1):
        m=re.match(r'(\d+)([A-Za-z_][A-Za-z0-9_]*)$',sym[i:])
        if m and len(m.group(2))==int(m.group(1)): return m.group(2)
    return sym
rows=[(c,[(nm(f[0]),f[1],f[2]) for f in fr]) for c,fr in j['rows']]
need=set(f[-1][1] for c,f in rows if f and re.fullmatch(r'dc\d+_x',f[-1][0]))
lines={}
with open(src,errors='replace') as fh:
    for i,l in enumerate(fh,1):
        if i in need: lines[i]=l
def base(n): return n.split('<')[0]
outer=collections.Counter(); sub=collections.Counter(); perc=collections.defaultdict(collections.Counter)
for c,frs in rows:
    if not frs: outer['unsym']+=c; continue
    o=frs[-1][0]
    k=('dc_x' if re.fullmatch(r'dc\d+_x',o) else '_s' if re.fullmatch(r'u\d+_\d+_s',o) else '_f(noinl)' if re.fullmatch(r'u\d+_\d+_f',o)
       else 'dw' if re.fullmatch(r'dw\d+',o) else 'dc' if re.fullmatch(r'dc\d+',o) else 'crun' if o.startswith('crun') else o if c>0 else 'x')
    outer[k]+=c
    if k!='dc_x': continue
    ns=[base(f[0]) for f in frs]
    if any(re.fullmatch(r'u\d+_\d+_f',n) for n in ns): kind='fast body (inlined _f)'
    elif any(n=='ne_all' or n=='ne_range' or n=='ne_bytes' for n in ns): kind='output value compare (ne_all)'
    elif any(n=='xne' for n in ns): kind='unknown-plane compare (xne)'
    elif any(n=='xld' for n in ns): kind='unknown-plane snapshot (xld)'
    elif any(re.fullmatch(r'u\d+_\d+',n) for n in ns): kind='unit entry test (wrapper u0_N)'
    else:
        t=lines.get(frs[-1][1],'')[frs[-1][2]-1:frs[-1][2]+40]
        if re.match(r'u\d+_\d+\(s\)',t): kind='unit call site'
        elif t.startswith('let o') or re.match(r's\.g\d+\.qv\d+; ',t): kind='output value snapshot (let oN=)'
        elif 'xo' in t or 'cx[' in t: kind='xo/cx bitmap test'
        elif t.startswith('((f') or t.startswith('(f'): kind='flags return pack'
        elif t.startswith('let mut') or t.startswith('f') : kind='flag/locals init, f|= '
        else: kind='other'
    sub[kind]+=c; perc[o][kind]+=c
print('classes (share of run, M instr scaled to %.3f G):'%(INSTR/1e9))
for k,v in outer.most_common(10): print(f'  {k:14s} {100*v/TOT:6.2f}% {v/TOT*INSTR/1e6:8.1f}M')
tx=sum(sub.values())
print('inside dc_x symbols (%.1f M):'%(tx/TOT*INSTR/1e6))
for k,v in sub.most_common(): print(f'  {k:40s} {v/TOT*INSTR/1e6:8.1f}M {100*v/tx:5.1f}% of dc_x')
if len(sys.argv)>4:
    print('top dc_x:')
    for o,cn in sorted(perc.items(),key=lambda kv:-sum(kv[1].values()))[:int(sys.argv[4])]:
        print(' ',o,round(sum(cn.values())/TOT*INSTR/1e6,1),'M',{k.split(' (')[0]:round(v/TOT*INSTR/1e6,1) for k,v in cn.most_common()})
