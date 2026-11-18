#!/usr/bin/env python3
# dup.py data binary K : share of EXECUTED code bytes that are duplicated (identical modulo displacements/immediates/targets)
import sys, re, subprocess, collections
import numpy as np
data, binp = sys.argv[1:3]
K = int(sys.argv[3]) if len(sys.argv) > 3 else 24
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
# disassemble
od = subprocess.Popen(['objdump', '-d', '--no-show-raw-insn', '-M', 'intel', '-w', binp], stdout=subprocess.PIPE, text=True, bufsize=1 << 20)
fre = re.compile(r'^([0-9a-f]+) <(.*)>:$')
ire = re.compile(r'^\s*([0-9a-f]+):\t(.*)$')
hexre = re.compile(r'0x[0-9a-f]+|\b[0-9a-f]{4,}\b')
disp = re.compile(r'\[([^\]]*)\]')
def norm(t):
    t = t.split('#')[0].split('<')[0].strip()
    t = re.sub(r'\[([a-z0-9]+)(\s*[+-]\s*0x[0-9a-f]+)?\]', r'[\1]', t)
    t = re.sub(r'\[([a-z0-9]+)\s*\+\s*([a-z0-9]+\*\d)\s*([+-]\s*0x[0-9a-f]+)?\]', r'[\1+\2]', t)
    t = re.sub(r'0x[0-9a-f]+', 'I', t)
    t = re.sub(r'\b\d+\b', 'I', t)
    return t
funcs = []  # (name, [(addr, size, normtext)])
cur = None; prev = None
for line in od.stdout:
    line = line.rstrip('\n')
    m = fre.match(line)
    if m:
        cur = (m.group(2), []); funcs.append(cur); prev = None; continue
    m = ire.match(line)
    if m and cur is not None:
        a = int(m.group(1), 16)
        if prev is not None: prev[1] = a - prev[0]
        prev = [a, 1, norm(m.group(2))]
        cur[1].append(prev)
for f in funcs:
    pass
def ex(a, s): return cov[a] > 0 if T0 <= a < T0 + TSZ else False
def cls(n):
    n = re.sub(r'.*::', '', n)
    m = re.match(r'(dw|dcN_x|dc_x|dc|crun|cra|ccm|u\d+_\d+_s|u\d+_\d+_f|shs|u\d+_\d+|p\d+)', n)
    s = re.sub(r'\d+', 'N', n)
    return s
tot = 0; totv = 0.0
# 1. whole function level
fh = collections.defaultdict(list)
fexb = []
for name, ins in funcs:
    exb = sum(s for a, s, t in ins if ex(a, s))
    vis = sum(s * cov[a] for a, s, t in ins if ex(a, s))
    if exb == 0: continue
    h = hash(tuple(t for a, s, t in ins))
    fh[h].append((name, exb, vis, sum(s for a, s, t in ins)))
    tot += exb; totv += vis
print('executed bytes %.0f KB, byte-visits %.3g' % (tot / 1024, totv))
dupb = sum(sum(x[1] for x in v) for v in fh.values() if len(v) > 1)
dupb_extra = sum(sum(x[1] for x in v) - max(x[1] for x in v) for v in fh.values() if len(v) > 1)
dupv = sum(sum(x[2] for x in v) for v in fh.values() if len(v) > 1)
print('1. whole-function identical (norm): groups>1: %d functions %.0f KB executed (%.1f%%), savable (all but one copy) %.0f KB (%.1f%%), visit share %.1f%%' % (
    sum(len(v) for v in fh.values() if len(v) > 1), dupb / 1024, 100 * dupb / tot, dupb_extra / 1024, 100 * dupb_extra / tot, 100 * dupv / totv))
bycls = collections.defaultdict(lambda: [0, 0, 0])
for v in fh.values():
    for x in v:
        c = cls(x[0]); bycls[c][0] += x[1]
        if len(v) > 1: bycls[c][1] += x[1]; bycls[c][2] += x[1] - 0 if False else 0
print('   by class: executed KB / in-duplicate-group KB')
for c, (e, dd, _) in sorted(bycls.items(), key=lambda kv: -kv[1][0])[:10]:
    print('   %-30s %7.0f %7.0f' % (c, e / 1024, dd / 1024))
# 2. K-gram windows over executed instructions (within function, consecutive instrs; window counted if its first instr executed)
wins = collections.Counter()
fl = []
for name, ins in funcs:
    ts = [t for a, s, t in ins]
    n = len(ins)
    for i in range(0, n - K + 1):
        if not ex(ins[i][0], 1): continue
        wins[hash(tuple(ts[i:i + K]))] += 1
# coverage: an executed instruction is "dup" if some window containing it has count>=2
dupmark_b = 0; dupmark_v = 0.0; dupmark_unique_extra = 0.0
cb = collections.defaultdict(lambda: [0, 0])
seen_groups = {}
for name, ins in funcs:
    ts = [t for a, s, t in ins]
    n = len(ins)
    if n < K: continue
    isd = np.zeros(n, dtype=bool)
    for i in range(0, n - K + 1):
        if not ex(ins[i][0], 1): continue
        if wins[hash(tuple(ts[i:i + K]))] >= 2:
            isd[i:i + K] = True
    c = cls(name)
    for j, (a, s, t) in enumerate(ins):
        if not ex(a, s): continue
        cb[c][0] += s
        if isd[j]:
            cb[c][1] += s; dupmark_b += s; dupmark_v += s * cov[a]
print('2. window K=%d instrs (normalised): executed bytes in a window that occurs >=2 times anywhere: %.0f KB (%.1f%% of bytes), visit share %.1f%%' % (K, dupmark_b / 1024, 100 * dupmark_b / tot, 100 * dupmark_v / totv))
# savable estimate: bytes in windows minus one copy: sum over windows (count-1)/count weights
sav = 0.0
for name, ins in funcs:
    ts = [t for a, s, t in ins]; n = len(ins)
    if n < K: continue
    # per-instruction best (max) count among windows covering it; savable = size*(1-1/count)
    best = np.ones(n)
    for i in range(0, n - K + 1):
        if not ex(ins[i][0], 1): continue
        c = wins[hash(tuple(ts[i:i + K]))]
        if c >= 2:
            seg = best[i:i + K]; np.maximum(seg, c, out=seg)
    for j, (a, s, t) in enumerate(ins):
        if ex(a, s): sav += s * (1 - 1 / best[j])
print('   savable if every such window existed once (one copy of each): %.0f KB (%.1f%% of executed bytes)' % (sav / 1024, 100 * sav / tot))
for c, (e, dd) in sorted(cb.items(), key=lambda kv: -kv[1][0])[:10]:
    print('   %-30s %7.0f exec KB, %7.0f in dup windows (%.0f%%)' % (c, e / 1024, dd / 1024, 100 * dd / max(e, 1)))
