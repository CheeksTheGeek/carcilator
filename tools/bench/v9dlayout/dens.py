#!/usr/bin/env python3
"""dens.py PERF.data LAYOUT.json SDBASE : per field class, lines touched, distinct fields touched, touched bytes vs line bytes."""
import sys, subprocess, json, re, bisect, collections
data, lay, base = sys.argv[1], json.load(open(sys.argv[2])), int(sys.argv[3], 16)
F = lay['fields']; offs = [f[0] for f in F]
out = subprocess.run(['perf','script','-i',data,'-F','comm,ip,addr,data_src'], capture_output=True, text=True).stdout
cnt = collections.Counter(); fm = collections.Counter()
for l in out.splitlines():
    m = re.match(r'\s*(\S+)\s+([0-9a-f]+)\s+([0-9a-f]+)\s+\|OP (LOAD|STORE)\|LVL ([^|]*)\|.*?\s+([0-9a-f]+)', l)
    if not m or not m.group(1).startswith('n_top') or int(m.group(6), 16) >> 63: continue
    o = int(m.group(2), 16) - base
    if 0 <= o < lay['size']:
        i = bisect.bisect_right(offs, o) - 1
        cnt[i] += 1
        if m.group(5) != 'L1 hit': fm[i] += 1
cl = lambda n: re.sub(r'\d+', 'N', n.split('.')[-1])
agg = collections.defaultdict(lambda: [set(), 0, 0, 0, 0])  # lines, fields, bytes, accesses, misses
for i, c in cnt.items():
    off, sz, name, t = F[i]; k = cl(name); a = agg[k]
    for ln in range(off // 64, (off + sz - 1) // 64 + 1): a[0].add(ln)
    a[1] += 1; a[2] += sz; a[3] += c; a[4] += fm[i]
tot_fields = collections.Counter(cl(f[2]) for f in F); tot_bytes = collections.Counter()
for f in F: tot_bytes[cl(f[2])] += f[1]
print('class  lines_touched fields_touched/all touched_bytes/(lines*64) accesses misses')
for k, a in sorted(agg.items(), key=lambda x: -x[1][4]):
    print(f'{k:6s} {len(a[0]):5d} {a[1]:6d}/{tot_fields[k]:<6d} {a[2]:6d}/{len(a[0])*64:<6d} = {100*a[2]/(len(a[0])*64):4.0f}%  {a[3]:7d} {a[4]:6d}')
