"""Which C functions of pcieVhost must be `async` in Rust: those that can reach a tick exchange (VWrite/VRead whose delta
argument is not a non-zero literal, excluding PVH_FATAL/PVH_STOP/PVH_FINISH which become a synchronous stop).
Usage: python3 tools/async_set.py [C src dir]  -> prints the roots and the async set per file."""
import re, sys, collections
SRC = sys.argv[1] if len(sys.argv) > 1 else '/root/lab/pcievhost-oracle/src/'
FILES = ['pcie.c', 'pcie_utils.c', 'ltssm.c', 'displink.c', 'mem.c', 'codec.c', 'codec_gen3.c', 'framing_gen3.c', 'codec_si.c',
         'si_channel.c', 'si_eq.c', 'si_noise.c', 'si_pam4.c', 'si_ssc.c', 'si_margin.c', 'si_com.c', 'si_stateye.c',
         'si_compliance.c', 'si_gen7.c', 'fec.c', 'flit.c', 'flit6_codec.c', 'flit_stream.c', 'gen6_flit.c', 'gen6_nego.c']


def strip(t):
    t = re.sub(r'/\*.*?\*/', ' ', t, flags=re.S)
    t = re.sub(r'//[^\n]*', ' ', t)
    return re.sub(r'"(?:\\.|[^"\\])*"', '""', t)


defs = {}  # name -> (file, body)
for f in FILES:
    t = strip(open(SRC + f, errors='replace').read())
    for m in re.finditer(r'^[A-Za-z_][\w\s\*]*?\b([A-Za-z_]\w*)\s*\(([^;{]*?)\)\s*\{', t, flags=re.M):
        name = m.group(1)
        if name in ('if', 'while', 'for', 'switch'):
            continue
        i = m.end() - 1
        d = 0
        j = i
        while j < len(t):
            if t[j] == '{':
                d += 1
            elif t[j] == '}':
                d -= 1
                if d == 0:
                    break
            j += 1
        defs[name] = (f, t[i:j + 1])

roots = {}
for n, (f, b) in defs.items():
    for m in re.finditer(r'\bV(Write|Read)\s*\(([^;]*?)\)\s*;', b):
        args = [a.strip() for a in re.split(r',(?![^()]*\))', m.group(2))]
        if args and args[0] in ('PVH_FATAL', 'PVH_STOP', 'PVH_FINISH'):
            continue
        delta = args[2] if len(args) > 2 else '?'
        if re.fullmatch(r'[1-9]\d*|true', delta):
            continue
        roots.setdefault(n, []).append(f'V{m.group(1)}({args[0]}, delta={delta})')

calls = {n: set(re.findall(r'\b([A-Za-z_]\w*)\s*\(', b)) & set(defs) for n, (f, b) in defs.items()}
asyn = set(roots)
changed = True
while changed:
    changed = False
    for n, cs in calls.items():
        if n not in asyn and cs & asyn:
            asyn.add(n)
            changed = True

by = collections.defaultdict(list)
for n in sorted(asyn):
    by[defs[n][0]].append(n)
print('ROOTS (tick exchanges):')
for n, r in sorted(roots.items()):
    print(f'  {n} [{defs[n][0]}]: ' + '; '.join(sorted(set(r))))
print(f'\nASYNC ({len(asyn)} of {len(defs)} functions):')
for f in FILES:
    if by[f]:
        print(f'  {f}: ' + ' '.join(by[f]))
