#!/usr/bin/env python3
"""rerun.py <src.sv> <outdir> <probe>...  writes <outdir>/<basename> holding the header and only the named probes
(so tests/lrm/lrmB/run.sh can re-run just those; probe names in its output stay <base>__<probe>)."""
import sys, re, os
src, out = sys.argv[1], sys.argv[2]
names = set(sys.argv[3:])
segs = re.split(r'^(//// PROBE \S+\n)', open(src).read(), flags=re.M)
res = segs[0]
for i in range(1, len(segs), 2):
    if segs[i].split()[2] in names: res += segs[i] + segs[i + 1]
os.makedirs(out, exist_ok=True)
open(os.path.join(out, os.path.basename(src)), 'w').write(res)
