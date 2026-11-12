import pickle,re,sys,collections
em=pickle.load(open(sys.argv[1],'rb')); src=sys.argv[2]
def nm(sym):
    sym=sym.strip()
    if not sym.startswith('_R'): return sym
    for i in range(len(sym)-1,0,-1):
        m=re.match(r'(\d+)([A-Za-z_][A-Za-z0-9_]*)$',sym[i:])
        if m and len(m.group(2))==int(m.group(1)): return m.group(2)
    return sym
rows=[(a,s,[(nm(f[0]),f[1],f[2]) for f in fr]) for a,s,fr in em]
need=set()
for a,s,f in rows:
    if f and re.fullmatch(r'(dw\d+|dc\d+)',f[-1][0]):
        for x in f:
            if re.fullmatch(r'dc\d+',x[0]) or re.fullmatch(r'dw\d+',x[0]): need.add(x[1])
lines={}
with open(src,errors='replace') as fh:
    for i,l in enumerate(fh,1):
        if i in need: lines[i]=l
def kind(frs):
    ns=[f[0].split('<')[0] for f in frs]
    inner=ns[:-1]
    if any(n in ('ne_all','ne_range','ne_bytes') for n in inner): return 'cluster output value compare (ne_all)'
    if any(n in ('diff','diff_t') for n in inner): return 'cluster output block diff (track::diff)'
    if any(n=='snap' for n in inner): return 'cluster output block snapshot (track::snap)'
    if any(n=='xne' for n in inner): return 'unknown-plane compare (xne)'
    if any(n=='xld' for n in inner): return 'unknown-plane snapshot (xld)'
    if any(re.fullmatch(r'u\d+_\d+_f',n) for n in inner): return 'unit fast bodies (two-state work + store checks)'
    if any(re.fullmatch(r'u\d+_\d+',n) for n in inner): return 'unit wrappers/steps'
    if any(n.startswith('xb_') or n in ('xbp','xbw','xflip','xb_clr','xbc') for n in inner): return 'x-bitmap ops (epilogue clears, xflip)'
    d=[x for x in frs if re.fullmatch(r'dc\d+',x[0])]
    if not d: return 'dirty walk own (dm tests, loop)'
    x=d[-1]; t=lines.get(x[1],'')[x[2]-1:x[2]+60]
    if t.startswith('carcilator_rt::native::quad::xl((') or t.startswith('carcilator_rt::native::quad::xh(('): return 'cluster guard (X bitmap/array tests)'
    if re.match(r'(s\.dm\[|\(?\(?f\d+ as u64|\(\(f|rm\d+ != 0 \|\| xf|\(rm\d+|cm\d+)',t) or 'dm[' in t[:30] or 'as u64) <<' in t[:40]: return 'epilogue marks (dm/lm/any-changed flags)'
    if t.startswith('xo') or 'xo' in t[:12]: return 'unknown-plane flag tests'
    return 'cluster other (locals, fused steps, glue)'
cnt=collections.Counter(); ni=collections.Counter(); top=collections.Counter()
for a,s,frs in rows:
    if not frs: top['nosym']+=s; continue
    o=frs[-1][0]
    c=re.sub(r'\d+','N',o); top[c]+=s
    if re.fullmatch(r'(dw\d+|dc\d+)',o): cnt[kind(frs)]+=s; ni[kind(frs)]+=1
print('--- exec bytes by outermost function class (KB)')
for k,v in top.most_common(12): print(f'  {k:14s} {v/1024:8.1f}')
t=sum(cnt.values()); print(f'--- dw+dc exec bytes {t/1024:.1f} KB by construct')
for k,v in cnt.most_common(): print(f'  {k:55s} {v/1024:8.1f} KB  {ni[k]:7d} insns')
