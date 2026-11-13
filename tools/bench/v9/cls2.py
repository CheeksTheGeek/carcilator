#!/usr/bin/env python3
"""cls2.py data [topN]: symbol-class shares (percent of samples) of a perf.data (instructions:u). JSON on stdout."""
import re, subprocess, sys, json, collections
data = sys.argv[1]; topn = int(sys.argv[2]) if len(sys.argv) > 2 else 15
txt = subprocess.run(['perf', 'report', '-i', data, '--stdio', '--no-children', '--sort', 'dso,sym', '-n', '--percent-limit', '0'], capture_output=True, text=True).stdout
def last(sym):
    sym = sym.strip()
    if not sym.startswith('_R'): return sym
    for i in range(len(sym) - 1, 0, -1):
        m = re.match(r'(\d+)([A-Za-z_][A-Za-z0-9_]*)$', sym[i:])
        if m and len(m.group(2)) == int(m.group(1)): return m.group(2)
    return sym
def klass(nm, dso, raw):
    if dso.startswith('libc') or dso.startswith('ld-') or dso.startswith('libm') or dso.startswith('libstdc') or dso.startswith('[kernel'): return 'libc/sys'
    if re.fullmatch(r'dc\d+_x', nm): return 'dc_x (X dispatch)'
    if re.fullmatch(r'u\d+_\d+_s', nm) or re.fullmatch(r'u\d+_\d+', nm): return '_s slow unit'
    if re.fullmatch(r'u\d+_\d+_f', nm): return '_f fast cluster'
    if re.fullmatch(r'dc\d+', nm): return 'dc dispatch'
    if re.fullmatch(r'dw\d+', nm): return 'dw dirty walk (+inlined)'
    if nm.startswith('crun') or nm.startswith('ccm'): return 'crun/ccm clocked'
    if nm.startswith('xl') or nm in ('xflip',) or nm.startswith('x_'): return 'xl/xflip X tests'
    if nm in ('static_eval',): return 'static_eval'
    if nm in ('dirty_scan', 'run_dirty', 'settle', 'run'): return 'dirty_scan/run_dirty/settle'
    if '5World' in raw or 'carcilator_rt6native6kernel' in raw: return 'event kernel/runtime'
    if 'carcilator_rt' in raw: return 'rt helpers (BitVec/mem)'
    if 'smallvec' in raw or 'vec_deque' in raw or 'alloc' in raw or 'core' in raw: return 'std/alloc'
    # Verilator-style
    if raw.startswith('Vsim') or raw.startswith('_ZN') : return 'other'
    return 'other'
rows = collections.Counter(); cls = collections.Counter(); tot = 0; top = []
for l in txt.splitlines():
    if l.startswith('#') or not l.strip(): continue
    m = re.match(r'\s*([\d.]+)%\s+(\d+)\s+(\S+)\s+\[(.)\]\s+(.*)$', l)
    if not m: continue
    n = int(m.group(2)); dso = m.group(3); raw = m.group(5).strip(); nm = last(raw)
    rows[nm] += n; cls[klass(nm, dso, raw)] += n; tot += n
res = dict(samples=tot, classes={k: round(100 * v / tot, 2) for k, v in cls.most_common()},
           top=[(k, round(100 * v / tot, 2)) for k, v in rows.most_common(topn)])
print(json.dumps(res))
