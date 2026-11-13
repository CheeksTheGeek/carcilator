#!/usr/bin/env python3
# perf_dcsplit.py <sym.json from perf_symb.py> <instr total G>: instructions of the dw/dc cluster functions by kind (guard, snapshot, compare, marks, body, ...), classified by the inline frames
# and the generated source text at the frame column (lane v9-dcfast); the "dcN" frame of an inlined cluster gives the text, so a cluster inlined into its dirty walk is split too.
import json,re,sys,collections
j=json.load(open(sys.argv[1])); INSTR=float(sys.argv[2]); TOT=j['total']
R=re.compile(r'(dw\d+|dc\d+_x|dc\d+|crun\d+|ccm\d+|u\d+_\d+_[sf]|u\d+_\d+|static_eval|xflip)$')
def nm(s):
    m=R.search(s.strip()); return m.group(1) if m else s.strip()
def base(n): return n.split('<')[0]
cache={}
def srcline(path,ln):
    if path not in cache:
        try: cache[path]=open(path,errors='replace').read().split('\n')
        except Exception: cache[path]=[]
    L=cache[path]; return L[ln-1] if 0<ln<=len(L) else ''
cls=collections.Counter(); kinds=collections.Counter(); ex=collections.defaultdict(collections.Counter)
for n,frs in j['rows']:
    if not frs: cls['unsym']+=n; continue
    o=nm(frs[-1][0])
    if o.startswith('dw'): k='dw'
    elif re.fullmatch(r'dc\d+_x',o): k='dc_x'
    elif o.startswith('dc'): k='dc'
    elif o.startswith('crun') or o.startswith('ccm'): k='crun/ccm'
    elif re.fullmatch(r'u\d+_\d+_s',o): k='u_s'
    elif re.fullmatch(r'u\d+_\d+_f',o): k='u_f'
    else: k='other'
    cls[k]+=n
    if k not in ('dw','dc'): continue
    names=[base(nm(f[0])) for f in frs]
    inner=[x for x in names[:-1]]
    # innermost helper names
    kind=None
    for x in names:
        if x in('snap','snap_at'): kind='snapshot (track::snap)'; break
        if x in ('diff',): kind='diff (track::diff)'; break
        if x in ('ne_at','ne_all','ne_range','ne_bytes','xne'): kind='compare (ne_*/xne)'; break
        if x in ('xld',): kind='unknown plane load'; break
        if x in ('w_get','w_put','get_bits','put_bits'): kind='wide w_get/w_put'; break
        if x.startswith('xl'): kind='xl guard'; break
    if kind is None:
        if any(re.fullmatch(r'u\d+_\d+_[fq]\w*',x) or re.fullmatch(r'u\d+_\d+',x) for x in inner): kind='unit fn inlined (u*_f/_q)'
    if kind is None:
        fr=frs[-1]
        for ff in frs:
            if re.fullmatch(r'dc\d+',nm(ff[0])): fr=ff; break
        t=srcline(fr[3],fr[1])[max(fr[2]-1,0):fr[2]+60]
        if t.startswith('s.dm[') or t.startswith('s.cm[') or 'dm[' in t[:12] or 'cm[' in t[:12]: kind='epilogue marks (dm/cm |=)'
        elif t.startswith('let rb') or 'snap' in t[:40]: kind='snapshot (track::snap)'
        elif t.startswith('let rm') or t.startswith('f0 |= (rm') or t.startswith('f') and '|=' in t[:12]: kind='flags/diff'
        elif 'cx[' in t[:30] or t.startswith('if carcilator_rt::native::quad::xl'): kind='guard cx/xl'
        elif t.startswith('let fx') or t.startswith('xf'): kind='slow call/xf'
        elif t.startswith('if rm') or t.startswith('if f') or t.startswith('} if'): kind='any-changed test'
        elif t.startswith('let mut f') : kind='flag init'
        elif t.startswith('let o'): kind='output snapshot let o'
        elif t.startswith("'u") or t.startswith('let v') or t.startswith('break') or t.startswith('s.g') or t.startswith('fv'): kind='fast body text'
        else: kind='other:'+re.sub(r'\d+','N',t[:16])
    kinds[kind]+=n; ex[kind][k]+=n
def coarse(k):
    if k.startswith('other:dcN(s') or k.startswith('other:dc'): return 'dispatch call dcN(s,k)'
    if k.startswith('other:xbc') or k.startswith('other:xbp'): return 'xbc/xbp epilogue clears'
    if k.startswith('other:w_') or 'N as u' in k or k.startswith('other:let') or k.startswith('other:((v') or k.startswith('other:(v') or k.startswith('other:fv') or k.startswith('other:s.g') or k.startswith('other:*') or k.startswith('other:v') or 'wide w_get' in k or k.startswith('fast body') or k.startswith('unit fn'): return 'body (fast text, units, wide ops)'
    if k.startswith('other:((f') or k.startswith('flags') or k.startswith('any-changed') or k.startswith('flag init') or k.startswith('other:f') or k.startswith('other:if rm'): return 'flags/any-changed'
    if k.startswith('compare') or k.startswith('diff'): return 'compare+diff (ne/xne/diff)'
    if k.startswith('unknown plane'): return 'unknown plane load (xld)'
    return k
agg=collections.Counter(); 
for k,v in kinds.items(): agg[coarse(k)]+=v
print('COARSE'); 
for k,v in agg.most_common(): print('  %-36s %6.2f G %5.1f%%'%(k,v/TOT*INSTR,100*v/sum(kinds.values())))
print('classes (G instr):',{k:round(v/TOT*INSTR,2) for k,v in cls.most_common()})
tot=sum(kinds.values())
print('inside dw+dc (%.2f G):'%(tot/TOT*INSTR))
for k,v in kinds.most_common(600): print('  %-34s %6.2f G %5.1f%%  dw=%.2f dc=%.2f'%(k,v/TOT*INSTR,100*v/tot,ex[k]['dw']/TOT*INSTR,ex[k]['dc']/TOT*INSTR))
