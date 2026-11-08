#!/usr/bin/env python3 -I
"""usage: wake.py CLMAP WKMAP WKWAKE ENGINE_SUBSTR [topn]
Per-cluster wake classes (CARC_PROF_WAKE) of the clusters whose first written variable contains ENGINE_SUBSTR."""
import sys, re, collections
clm, wkm, wkw, sub = sys.argv[1:5]; top = int(sys.argv[5]) if len(sys.argv) > 5 else 20
W = {}
for l in open(wkw):
    a, b = l.split(); W[int(a)] = int(b)
wname = {}
for l in open(clm):
    p = l.split(); c = int(p[1]); w = p.index('w'); wname[c] = p[w+1:]
def gen(n):  # signal name with instance indices masked
    return re.sub(r'\d+', '#', n)
tot = collections.Counter(); byvar = collections.defaultdict(lambda: [0, 0, 0, 0]); nclu = 0
cls_names = ['none', 'slice', 'real', 'first']
for l in open(wkm):
    p = l.split(); c = int(p[1]); base = int(p[3])
    if not any(sub in n for n in wname.get(c, [])[:1]): continue
    nclu += 1
    runs = W.get(base, 0)
    tot['runs'] += runs
    for cls in range(4):
        for st in range(3):
            tot[(cls_names[cls], st)] += W.get(base + 1 + cls*3 + st, 0)
    ri = p.index('r')
    for k, tok in enumerate(p[ri+1:]):
        f = tok.split('|'); name = f[1]; b = base + 13 + 6*k
        e = byvar[gen(name)]
        e[0] += W.get(b, 0); e[1] += W.get(b+1, 0); e[2] += W.get(b+4, 0); e[3] += W.get(b+5, 0)
print(f"clusters {nclu}, runs {tot['runs']}")
for cls in cls_names:
    print(f"  class {cls:6s}: out-changed {tot[(cls,0)]:>10d}  only-unmarked {tot[(cls,1)]:>10d}  nothing {tot[(cls,2)]:>10d}")
print("read variable (indices masked)                                      real-wakes  of-which-wasted  sole  sole-wasted")
for n, e in sorted(byvar.items(), key=lambda x: -x[1][0])[:top]:
    print(f"{n[-70:]:70s} {e[0]:10d} {e[1]:10d} {e[2]:10d} {e[3]:10d}")
