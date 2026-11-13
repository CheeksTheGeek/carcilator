#!/usr/bin/env python3
"""evalord.py LAYOUT.json DUMP HOT.pkl : lines occupied by the hot (sampled) fields of a plane under candidate orders."""
import sys, json, re, pickle, collections
lay = json.load(open(sys.argv[1])); acc, mis = pickle.load(open(sys.argv[3], 'rb'))
F = lay['fields']
rank = {}; hotf = {}
for l in open(sys.argv[2]):
    if l.startswith('R '):
        _, v, r, h = l.split(); rank[int(v)] = int(r); hotf[int(v)] = int(h)
def planes(prefix):
    out = []
    for i, (off, sz, name, t) in enumerate(F):
        n = name.split('.')[-1]
        m = re.fullmatch(prefix + r'(\d+)', n)
        if m: out.append((int(m.group(1)), sz, acc.get(i, 0), off))
    return out
def pack(items, key):
    items = sorted(items, key=key); off = 0; res = []
    for v, sz, a, _ in items:
        al = min(sz, 16) if sz in (1, 2, 4, 8, 16) else 8
        off = (off + al - 1) // al * al
        res.append((off, sz, a)); off += sz
    return res, off
def score(res):
    lines = collections.Counter()
    for off, sz, a in res:
        if a:
            for ln in range(off // 64, (off + sz - 1) // 64 + 1): lines[ln] += a
    tot = sum(lines.values()); acc_ = 0; n90 = None
    for i, (ln, c) in enumerate(sorted(lines.items(), key=lambda x: -x[1])):
        acc_ += c
        if n90 is None and acc_ * 10 >= 9 * tot: n90 = i + 1
    return len(lines), n90
cands = {
  'current (hot,class,rank)': lambda v, sz: (not hotf.get(v, 0), 1 if False else 0, -min(sz, 8), rank.get(v, 1 << 30), v),
  'class,rank (no hot)': lambda v, sz: (-min(sz, 8), rank.get(v, 1 << 30), v),
  'decl order': lambda v, sz: (v,),
  'class,decl': lambda v, sz: (-min(sz, 8), v),
  'hot,class,decl': lambda v, sz: (not hotf.get(v, 0), -min(sz, 8), v),
}
for B in (32, 128, 512, 2048):
    cands[f'decl blocks {B}, class'] = (lambda B: lambda v, sz: (v // B, -min(sz, 8), v))(B)
    cands[f'hot, decl blocks {B}, class'] = (lambda B: lambda v, sz: (not hotf.get(v, 0), v // B, -min(sz, 8), v))(B)
for pre in ('qv', 'qx'):
    items = planes(pre)
    print(pre, len(items), 'fields', sum(i[1] for i in items), 'bytes; hot', sum(1 for i in items if i[2]), 'bytes hot', sum(i[1] for i in items if i[2]))
    cur = [(o, sz, a) for v, sz, a, o in items]
    print(f'  {"actual layout":32s} lines {score(cur)}')
    for name, k in cands.items():
        res, tot = pack(items, lambda it: k(it[0], it[1]))
        print(f'  {name:32s} lines(hot, 90%) {score(res)}  struct {tot}')
