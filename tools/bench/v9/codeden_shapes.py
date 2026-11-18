#!/usr/bin/env python3
"""codeden_shapes.py DBG.pkl SYM.txt GENROOT : executed bytes of a model built with CARC_DEBUG_LINES=1, per generated-code shape.
DBG.pkl = codeden.py output; SYM.txt = `llvm-symbolizer --obj=BIN --inlining --functions=none < addrs` (addrs = 0x<addr> of every pickle row,
one per line); GENROOT = the model's `.<name>_rsn/c/` directory (the generated sources the line numbers refer to).
A row's line is its innermost frame inside GENROOT, so bytes inlined from carcilator-rt count for the generated line that called them."""
import pickle, re, collections, sys
R=pickle.load(open(sys.argv[1],'rb'))
sym=open(sys.argv[2]).read().split('\n\n')
rows=[(r[2],[x for x in s.strip('\n').split('\n') if x] or ['??']) for r,s in zip(R,sym)]
base=sys.argv[3]
cache={}
def lines(p):
    if p not in cache: cache[p]=open(p,errors='replace').read().split('\n')
    return cache[p]
SH=[
 ('dirty walk test+clear+call (dw)', r'^if s\.dm\[\d+\] & '),
 ('xbp: X-present bit update after a four-state store', r'xbp\(s|s\.xb\[b >> 3\]'),
 ('Qn dynamic index (index().and_then checked_sub)', r'\.index\(|checked_sub'),
 ('Qn mux/eq/raw/from_planes (plane ops)', r'Qn::|\.mux|\.eq\(|from_planes|\.rep\(|\.put\(|set_slice|\.sel::|\.ext::|qsel_pl|qput_pl'),
 ('X snapshot/compare (xld/xne/qpack/ne_pl/ne_all/diff/snap)', r'xld\(|xne\(|qpack|ne_pl|ne_all|track::diff|track::snap|ne_at|snap_at'),
 ('dual-path entry guards (xl(cx..)/xl(xb..))', r'xl\('),
 ('change mark: ch/dm/cm/rm/f-flags', r's\.dm\[\d+\] \|=|s\.cm\[|\bch\b|wrapping_neg|\brm\d+|\bf\d+ \|='),
 ('partial-field store (v & !M) | (x<<k)', r'& !0x[0-9a-f]+u\d+\) \| \(\('),
 ('wide get/put (w_get/w_put/dst[q])', r'w_get|w_put|dst\[q\]|selb|setb'),
 ('plain unit statement (let vN = .. ; svar = ..)', r'^(let v\d+|v\d+ =|s\.g\d+\.qv\d+ =)'),
]
c=collections.Counter(); sites=collections.defaultdict(set); tot=0
for rr,(s,fr) in zip(R,rows):
    tot+=s
    gen=[x for x in fr if x.startswith(base)]
    if not gen: continue
    p,ln,col=gen[0].rsplit(':',2)
    if int(ln)==0: continue
    L=lines(p)[int(ln)-1]; co=int(col)
    snip=L[max(co-1,0):co+140] if len(L)>600 else L.strip()
    for n,pt in SH:
        if re.search(pt,snip): c[n]+=s; sites[n].add((p,ln,col if len(L)>600 else 0)); break
for n,b in c.most_common(): print('%7.1f KB %5.1f%% sites %6d %5.1f B/site  %s'%(b/1024,100*b/tot,len(sites[n]),b/len(sites[n]),n))
