#!/usr/bin/env python3
"""Run sv-tests' tools/runner for one runner over every test, in parallel, and write a TSV.

usage: run_suite.py SVTESTS_DIR RUNNER OUTDIR JOBS [TEST_RE]
env: CARCILATOR_BIN (carcilator runners), PATH must hold the reference verilator for RUNNER=Verilator.
The runner dir is SVTESTS_DIR/tools/runners (copy Carcilator_*.py there). Verdict recomputation
mirrors tools/runner exactly: passed = rc<126 and should_fail == (rc != 0), and for mode
'simulation' also tools/logparser.parseLog(output).
"""
import os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

sv, runner, out, jobs = sys.argv[1], sys.argv[2], os.path.abspath(sys.argv[3]), int(sys.argv[4])
pat = re.compile(sys.argv[5]) if len(sys.argv) > 5 else None
sys.path.insert(0, os.path.join(sv, 'tools'))
from logparser import parseLog

env = dict(os.environ, OUT_DIR=out, CONF_DIR=f'{sv}/conf', TESTS_DIR=f'{sv}/tests',
           RUNNERS_DIR=f'{sv}/tools/runners', THIRD_PARTY_DIR=f'{sv}/third_party', GENERATORS_DIR=f'{sv}/generators')
tests = []
for d, _, fs in os.walk(f'{sv}/tests'):
    for f in fs:
        if f.lower().endswith('.sv'):
            tests.append(os.path.relpath(os.path.join(d, f), f'{sv}/tests'))
tests = sorted(t for t in tests if not pat or pat.search(t))
os.makedirs(f'{out}/logs/{runner}', exist_ok=True)
venvpy = [os.environ.get('SVT_PY', sys.executable)]

def run(t):
    log = f'{out}/logs/{runner}/{t}.log'
    if not os.path.exists(log):
        subprocess.run(venvpy + [f'{sv}/tools/runner', '--runner', runner, '--test', t, '--out', log, '--quiet'],
                       cwd=sv, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return t

with ThreadPoolExecutor(jobs) as ex:
    list(ex.map(run, tests))

rows = []
for t in tests:
    log = f'{out}/logs/{runner}/{t}.log'
    chap = t.split('/')[0]
    if not os.path.exists(log):
        rows.append((t, chap, 'NOLOG', '', '', '', '', '')); continue
    txt = open(log, errors='replace').read()
    if not txt.strip():
        rows.append((t, chap, 'SKIP', '', '', '', '', '')); continue
    head, _, body = txt.partition('\n\n')
    p = dict(l.split(': ', 1) for l in head.split('\n') if ': ' in l)
    rc = int(p['rc']); sf = p['should_fail'] == '1'; mode = p['mode']
    crashed = rc >= 126
    passed = (not crashed) and sf == (rc != 0)
    if passed and mode == 'simulation':
        passed = parseLog(body)
    rows.append((t, chap, 'PASS' if passed else 'FAIL', mode, rc, int(sf), p.get('should_fail_because', ''), p.get('tags', '')))
with open(f'{out}/{runner}.tsv', 'w') as f:
    f.write('test\tchapter\tverdict\tmode\trc\tshould_fail\tshould_fail_because\ttags\n')
    for r in rows:
        f.write('\t'.join(map(str, r)) + '\n')
print(runner, 'tests', len(tests), 'PASS', sum(r[2] == 'PASS' for r in rows), 'FAIL', sum(r[2] == 'FAIL' for r in rows),
      'SKIP', sum(r[2] == 'SKIP' for r in rows), 'NOLOG', sum(r[2] == 'NOLOG' for r in rows))
