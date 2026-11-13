#!/usr/bin/env python3
"""attr.py PERF.data LAYOUT.json SDBASE [topn]: L1d-miss attribution of IBS-op samples by state field class and by function class."""
import sys, subprocess, json, re, bisect, collections
data, lay, base = sys.argv[1], json.load(open(sys.argv[2])), int(sys.argv[3], 16)
topn = int(sys.argv[4]) if len(sys.argv) > 4 else 12
F = lay['fields']; offs = [f[0] for f in F]
out = subprocess.run(['perf','script','-i',data,'-F','comm,ip,sym,addr,data_src'], capture_output=True, text=True).stdout
def fclass(name):
    n = name.split('.')[-1]
    return re.sub(r'\d+', 'N', n)
def sclass(n):
    mm = re.search(r'\d+(dw\d+|dc\d+_x|dc\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|crun\d*|cra\d+_\d+|ccm\d*|static_eval|trig_\w+|real_main)$', n)
    if mm: return re.sub(r'\d+', 'N', mm.group(1))
    if 'carcilator_rt' in n or 'carcilator_rt' in n: return 'rt'
    return 'other:' + n[:40]
tot = 0; miss = 0
byf = collections.Counter(); byfm = collections.Counter(); bys = collections.Counter(); bysm = collections.Counter()
reg = collections.Counter(); regm = collections.Counter()
fline = collections.Counter(); fline_m = collections.Counter()
pair = collections.Counter()
lvls = collections.Counter()
for l in out.splitlines():
    m = re.match(r'\s*(\S+)\s+([0-9a-f]+)\s+([0-9a-f]+)\s+\|OP (LOAD|STORE)\|LVL ([^|]*)\|.*?\s+([0-9a-f]+)\s+(.*)$', l)
    if not m: continue
    comm, addr, ds, op, lvl, ip, sym = m.groups()
    if not comm.startswith('n_top') or int(ip, 16) >> 63: continue
    a = int(addr, 16)
    tot += 1; ismiss = lvl != 'L1 hit'; miss += ismiss
    lvls[lvl] += 1
    o = a - base
    if 0 <= o < lay['size']:
        i = bisect.bisect_right(offs, o) - 1
        fc = fclass(F[i][2]); line = (o // 64)
        r = 'sd'
    else:
        # outside D0: the rest of World (on the sim thread's stack), the stack proper, or heap/mmap
        ws = base - 0x400000  # World spans a few MB around its D0
        fc = 'world-other' if abs(a - base) < 0x600000 else ('stack?' if 0x7fffb7d8a000 <= a < 0x7ffff7d8b000 else 'heap/other'); r = 'other'; line = None
    sc = sclass(sym.split('+')[0].strip())
    byf[fc] += 1; bys[sc] += 1
    if ismiss:
        byfm[fc] += 1; bysm[sc] += 1; pair[(fc, sc)] += 1
        if line is not None: fline_m[line] += 1
    if line is not None: fline[line] += 1
print('samples', tot, 'L1 miss', miss, f'{100*miss/tot:.1f}%', dict(lvls))
print('-- by field class (all mem ops / L1 misses / miss share)')
for k, v in byf.most_common(topn): print(f'  {k:12s} {v:7d} {byfm[k]:6d} {100*byfm[k]/max(1,miss):5.1f}%')
print('-- by function class')
for k, v in bys.most_common(topn): print(f'  {k:24s} {v:7d} {bysm[k]:6d} {100*bysm[k]/max(1,miss):5.1f}%')
print('-- top (field class, function class) misses')
for (a, b), v in pair.most_common(topn + 6): print(f'  {a:12s} {b:20s} {v:6d} {100*v/max(1,miss):5.1f}%')
cum = sorted(fline.values(), reverse=True); T = sum(cum); acc = 0; marks = {}
for i, c in enumerate(cum):
    acc += c
    for q in (50, 80, 90, 95, 99):
        if q not in marks and acc * 100 >= q * T: marks[q] = i + 1
print('-- state lines holding x% of the D0 accesses:', marks)
cum = sorted(fline_m.values(), reverse=True); T = sum(cum); acc = 0; marks = {}
for i, c in enumerate(cum):
    acc += c
    for q in (50, 80, 90):
        if q not in marks and acc * 100 >= q * T: marks[q] = i + 1
print('-- state lines holding x% of the D0 misses:', marks)
print('-- distinct state lines touched', len(fline), 'with misses', len(fline_m), 'of', (lay['size']+63)//64)
