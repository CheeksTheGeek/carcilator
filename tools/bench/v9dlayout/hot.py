#!/usr/bin/env python3
"""hot.py LAYOUT.json SDBASE DATA... : merged per-field access counts over several IBS runs; hot-field sets per class."""
import sys, subprocess, json, re, bisect, collections, pickle
lay = json.load(open(sys.argv[1])); base = int(sys.argv[2], 16); files = sys.argv[3:]
F = lay['fields']; offs = [f[0] for f in F]
acc = collections.Counter(); mis = collections.Counter()
for data in files:
    out = subprocess.run(['perf','script','-i',data,'-F','comm,ip,addr,data_src'], capture_output=True, text=True).stdout
    for l in out.splitlines():
        m = re.match(r'\s*(\S+)\s+([0-9a-f]+)\s+([0-9a-f]+)\s+\|OP (LOAD|STORE)\|LVL ([^|]*)\|.*?\s+([0-9a-f]+)', l)
        if not m or not m.group(1).startswith('n_top') or int(m.group(6), 16) >> 63: continue
        o = int(m.group(2), 16) - base
        if 0 <= o < lay['size']:
            i = bisect.bisect_right(offs, o) - 1
            acc[i] += 1
            if m.group(5) != 'L1 hit': mis[i] += 1
pickle.dump((acc, mis), open('hot.pkl', 'wb'))
cl = lambda n: re.sub(r'\d+', 'N', n.split('.')[-1])
byc = collections.defaultdict(lambda: [0, 0, 0, set()])
for i, c in acc.items():
    off, sz, name, t = F[i]; k = cl(name); a = byc[k]
    a[0] += 1; a[1] += c; a[2] += sz
    for ln in range(off // 64, (off + sz - 1) // 64 + 1): a[3].add(ln)
for k, a in sorted(byc.items(), key=lambda x: -x[1][1])[:8]:
    print(f'{k:6s} hot fields {a[0]:6d}  accesses {a[1]:7d}  hot bytes {a[2]:6d}  lines {len(a[3]):4d}  ideal lines {a[2]/64:6.1f}')
