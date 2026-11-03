#!/usr/bin/env python3
"""Aggregate run_suite.py outputs into the report tables.

usage: analyze.py OUTDIR REPORT_PREFIX
reads OUTDIR/{Verilator,Carcilator_native,Carcilator_interp}.tsv and the logs, writes
REPORT_PREFIX-*.tsv files and prints markdown tables on stdout.
"""
import collections, csv, os, re, sys

out, prefix = sys.argv[1], sys.argv[2]
R = ['Verilator', 'Carcilator_native', 'Carcilator_interp']
rows = {}
for r in R:
    with open(f'{out}/{r}.tsv') as f:
        rows[r] = {x['test']: x for x in csv.DictReader(f, delimiter='\t')}
tests = sorted(rows['Verilator'])


def body(r, t):
    txt = open(f'{out}/logs/{r}/{t}.log', errors='replace').read()
    return txt.partition('\n\n')[2]


def first_err(r, t):
    b = body(r, t)
    for l in b.split('\n'):
        if l.startswith('%Error') or l.startswith('%Warning-') or 'panicked' in l or l.startswith('error'):
            return l
    for l in b.split('\n'):
        if l.startswith('Timeout'):
            return l
    return ''


def norm(l):
    l = re.sub(r'^%Error(-\w+)?: ?', '', l)
    l = re.sub(r'^/\S+?:\d+(:\d+)?: ?', '', l)
    l = re.sub(r"'[^']*'", "'X'", l)
    l = re.sub(r'\b\d+\b', 'N', l)
    return l.strip()[:110]


def cause(r, t):
    x = rows[r][t]
    sf = x['should_fail'] == '1'
    rc = int(x['rc'])
    b = body(r, t)
    if sf and rc == 0:
        return 'accepts illegal code (should_fail test returned 0)'
    if rc == 71:
        return 'timeout (rc 71)'
    if rc >= 126:
        return f'crash rc {rc}'
    if rc == 0 and x['mode'] == 'simulation':
        return 'simulation ran but :assert: failed / output mismatch'
    e = first_err(r, t)
    if not e:
        last = [l for l in b.split('\n') if l.strip()][-1:] or ['(no output)']
        return 'rc!=0, no %Error: ' + norm(last[0])
    # a native-only rejection or a runtime/rustc problem is its own cause
    return norm(e)


# ---- per chapter table
chaps = sorted({rows['Verilator'][t]['chapter'] for t in tests},
               key=lambda c: (0, int(c.split('-')[1])) if c.startswith('chapter-') else (1, c))
tab = []
for c in chaps:
    ts = [t for t in tests if rows['Verilator'][t]['chapter'] == c]
    tab.append((c, len(ts), *[sum(rows[r][t]['verdict'] == 'PASS' for t in ts) for r in R]))
tot = ('TOTAL', len(tests), *[sum(rows[r][t]['verdict'] == 'PASS' for t in tests) for r in R])
with open(prefix + '-chapters.tsv', 'w') as f:
    f.write('chapter\ttests\tverilator\tcarcilator_native\tcarcilator_interp\n')
    for t in tab + [tot]:
        f.write('\t'.join(map(str, t)) + '\n')
print('| chapter | tests | Verilator | Carcilator native | Carcilator interp |\n|---|---|---|---|---|')
for t in tab + [tot]:
    print('| ' + ' | '.join(map(str, t)) + ' |')

# ---- by mode / by kind
print('\n| kind | tests | Verilator | native | interp |\n|---|---|---|---|---|')
for name, pred in [('simulation (should pass)', lambda x: x['mode'] == 'simulation' and x['should_fail'] == '0'),
                   ('simulation (should_fail)', lambda x: x['mode'] == 'simulation' and x['should_fail'] == '1'),
                   ('lint/elab/parse (should pass)', lambda x: x['mode'] in ('elaboration', 'parsing') and x['should_fail'] == '0'),
                   ('lint/elab/parse (should_fail)', lambda x: x['mode'] in ('elaboration', 'parsing') and x['should_fail'] == '1'),
                   ('preprocessing', lambda x: x['mode'] == 'preprocessing')]:
    ts = [t for t in tests if pred(rows['Verilator'][t])]
    print(f'| {name} | {len(ts)} | ' + ' | '.join(str(sum(rows[r][t]['verdict'] == 'PASS' for t in ts)) for r in R) + ' |')

# ---- Verilator pass / we fail, per mode of ours
for r in R[1:]:
    lose = [t for t in tests if rows['Verilator'][t]['verdict'] == 'PASS' and rows[r][t]['verdict'] == 'FAIL']
    win = [t for t in tests if rows['Verilator'][t]['verdict'] == 'FAIL' and rows[r][t]['verdict'] == 'PASS']
    with open(f'{prefix}-{r}-verilator-pass-we-fail.tsv', 'w') as f:
        f.write('test\tchapter\tmode\tshould_fail\trc\tcause\n')
        for t in lose:
            f.write(f"{t}\t{rows[r][t]['chapter']}\t{rows[r][t]['mode']}\t{rows[r][t]['should_fail']}\t{rows[r][t]['rc']}\t{cause(r, t)}\n")
    with open(f'{prefix}-{r}-we-pass-verilator-fails.tsv', 'w') as f:
        f.write('test\tchapter\tmode\tshould_fail\tverilator_rc\tverilator_cause\n')
        for t in win:
            f.write(f"{t}\t{rows[r][t]['chapter']}\t{rows[r][t]['mode']}\t{rows[r][t]['should_fail']}\t{rows['Verilator'][t]['rc']}\t{cause('Verilator', t)}\n")
    cc = collections.Counter(cause(r, t) for t in lose)
    print(f'\n### {r}: Verilator passes, we fail: {len(lose)}; we pass, Verilator fails: {len(win)}')
    print('| count | cause |\n|---|---|')
    for k, n in cc.most_common(20):
        print(f'| {n} | {k} |')
    print(f'(other causes: {sum(cc.values()) - sum(n for _, n in cc.most_common(20))} tests in {max(0, len(cc) - 20)} causes)')

# ---- suspicious verdicts
SUS = re.compile(r'unsupported|not supported|not implemented|unimplemented|panick|internal error|rustc|cannot find|No such file|'
                 r'native-only|hybrid|not yet|todo|ICE|error\[E', re.I)
with open(prefix + '-suspicious-verdicts.tsv', 'w') as f:
    f.write('runner\ttest\tkind\tdetail\n')
    cnt = collections.Counter()
    for r in R:
        for t in tests:
            x = rows[r][t]
            if x['verdict'] != 'PASS':
                continue
            rc = int(x['rc'])
            b = body(r, t)
            if x['should_fail'] == '1' and rc != 0:
                e = first_err(r, t)
                if rc == 71:
                    k = 'should_fail passed by TIMEOUT'
                elif SUS.search(' '.join(l for l in b.split('\n') if l.startswith(('%Error', 'thread', 'error', 'terminate')))):
                    k = 'should_fail passed with unsupported/internal/tool error'
                elif not e:
                    k = 'should_fail passed with no diagnostic'
                else:
                    continue
                cnt[(r, k)] += 1
                f.write(f"{r}\t{t}\t{k}\t{norm(e)}\n")
            elif x['mode'] == 'simulation' and x['should_fail'] == '0':
                if not re.search(r':assert:', b):
                    cnt[(r, 'simulation pass with zero :assert: lines (vacuous)')] += 1
                    f.write(f"{r}\t{t}\tsimulation pass with zero :assert: lines (vacuous)\t\n")
            elif x['mode'] in ('elaboration', 'parsing') and x['should_fail'] == '0' and rc == 0:
                pass
print('\n### suspicious passes (runner verdict pass, probably not meaningful)')
print('| runner | kind | count |\n|---|---|---|')
for (r, k), n in sorted(cnt.items()):
    print(f'| {r} | {k} | {n} |')

# ---- native vs interp disagreement
d = [t for t in tests if rows['Carcilator_native'][t]['verdict'] != rows['Carcilator_interp'][t]['verdict']]
print(f'\nnative/interp verdict disagreements: {len(d)}')
with open(prefix + '-native-vs-interp.tsv', 'w') as f:
    f.write('test\tnative\tinterp\n')
    for t in d:
        f.write(f"{t}\t{rows['Carcilator_native'][t]['verdict']}\t{rows['Carcilator_interp'][t]['verdict']}\n")
