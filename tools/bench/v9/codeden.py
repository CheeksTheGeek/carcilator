#!/usr/bin/env python3
"""codeden.py DATA BINARY OUT.pkl : executed instructions (LBR coverage, the dupbytes.py method) with function, bytes, visits and text.
Writes a pickle: list of (func, addr, size, visits, text, jump-target visits or -1)."""
import sys, re, subprocess, pickle
import numpy as np
data, binp, outp = sys.argv[1:4]
rl = subprocess.run(['readelf', '-lW', binp], capture_output=True, text=True).stdout
for l in rl.splitlines():
    p = l.split()
    if p and p[0] == 'LOAD' and 'E' in (p[6] + (p[7] if len(p) > 7 else '')):
        T0 = int(p[2], 16); TSZ = int(p[5], 16); FO = int(p[1], 16)
delta = T0 - FO
mm = subprocess.run(['perf', 'script', '-i', data, '--show-mmap-events', '-F', 'ip'], capture_output=True, text=True).stdout
for l in mm.splitlines():
    if 'PERF_RECORD_MMAP2' in l and binp.split('/')[-1] in l and 'r-xp' in l:
        m = re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)', l); MS = int(m.group(1), 16); PGO = int(m.group(2), 16)
delta = delta - MS + PGO
N = T0 + TSZ + 64
d = np.zeros(N + 1, dtype=np.int64)
pr = subprocess.Popen(['perf', 'script', '-i', data, '-F', 'brstackoff'], stdout=subprocess.PIPE, text=True)
for line in pr.stdout:
    es = line.split()
    if len(es) < 2: continue
    fr = []; to = []
    for e in es:
        a = e.split('/'); fr.append(int(a[0], 16)); to.append(int(a[1], 16))
    for k in range(len(es) - 1):
        s = to[k + 1] + delta; e_ = fr[k] + delta
        if not (T0 <= s < T0 + TSZ and T0 <= e_ < T0 + TSZ and s <= e_ and e_ - s < 16384): continue
        d[s] += 1; d[e_ + 1] -= 1
cov = np.cumsum(d)[:N]
od = subprocess.Popen(['objdump', '-d', '--no-show-raw-insn', '-M', 'intel', '-w', binp], stdout=subprocess.PIPE, text=True, bufsize=1 << 20)
fre = re.compile(r'^([0-9a-f]+) <(.*)>:$')
ire = re.compile(r'^\s*([0-9a-f]+):\t(.*)$')
out = []; cur = None; prev = None
for line in od.stdout:
    line = line.rstrip('\n')
    m = fre.match(line)
    if m:
        cur = m.group(2); prev = None; continue
    m = ire.match(line)
    if m and cur is not None:
        a = int(m.group(1), 16)
        if prev is not None: prev[2] = a - prev[1]
        prev = [cur, a, 1, 0, m.group(2)]
        out.append(prev)
res = []
for f, a, s, v, t in out:
    if T0 <= a < T0 + TSZ and cov[a] > 0:
        mt = re.match(r'j\w+\s+([0-9a-f]+)\b', t)
        tc = int(cov[int(mt.group(1), 16)]) if mt and T0 <= int(mt.group(1), 16) < T0 + TSZ else -1
        res.append((f, a, s, int(cov[a]), t, tc))
pickle.dump(res, open(outp, 'wb'))
print(len(res), 'executed instructions', sum(r[2] for r in res) // 1024, 'KB')
