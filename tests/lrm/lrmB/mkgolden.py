#!/usr/bin/env python3
"""Writes <probe>.exp next to every probe file: the verdict lines a clause-conforming simulator prints
(one `PASS <rule>` per chk() / `// LOG` in each probe segment, in source order; `REJECT` for EXPECT-ERROR files)."""
import sys, re, glob, os
root = sys.argv[1]
for f in sorted(glob.glob(root + '/ch*/*.sv')):
    src = open(f).read()
    out = []
    if src.startswith('// EXPECT-ERROR'):
        out.append('REJECT (--lint-only exits nonzero): ' + src.split('\n', 1)[0].split(':', 1)[1].strip())
    else:
        segs = re.split(r'^//// PROBE (\S+)\n', src, flags=re.M)
        if len(segs) == 1:
            out += ['PASS ' + i for i in re.findall(r'chk\("([^"]+)"', src)]
        else:
            for i in range(1, len(segs), 2):
                out.append('# probe ' + segs[i])
                out += ['PASS ' + x for x in re.findall(r'chk\("([^"]+)"', segs[i + 1]) + re.findall(r'^// LOG (\S+)', segs[i + 1], flags=re.M)]
    open(f[:-3] + '.exp', 'w').write('\n'.join(out) + '\n')
print('ok')
