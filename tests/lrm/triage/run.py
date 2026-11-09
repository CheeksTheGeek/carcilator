#!/usr/bin/env python3
"""Run the triage reproducers on both engines and compare their PASS/FAIL lines with <name>.golden.

usage: run.py <carcilator-bin> <work-dir> [name ...]

Every reproducer is expected to be RED today (docs/lrm/verilator-regress-triage.md): the golden file is written from
the LRM, so a mismatch, a compile error or a missing line is the gap. Exit status is 0 when every reproducer is red
on at least one engine (as shipped) and 1 when one is green on both (a fixed gap: move it to a passing suite).
Output: name<TAB>engine<TAB>verdict<TAB>detail  (verdict = green | red)
"""
import os, re, shutil, subprocess, sys

BIN, WORK = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
HERE = os.path.dirname(os.path.abspath(__file__))
names = sys.argv[3:] or sorted(f[:-3] for f in os.listdir(HERE) if f.endswith('.sv'))
TO = int(os.environ.get('TRIAGE_TIMEOUT', '240'))


def run(cmd, cwd, env):
    e = dict(os.environ)
    e.update(env)
    try:
        p = subprocess.run(cmd, cwd=cwd, env=e, capture_output=True, text=True, timeout=TO)
        return p.returncode, p.stdout + p.stderr
    except subprocess.TimeoutExpired:
        return 124, 'timeout'


any_green_both = False
for n in names:
    gold = [l for l in open(os.path.join(HERE, n + '.golden')).read().split('\n') if l]
    verdicts = []
    for eng in ('interp', 'native'):
        d = os.path.join(WORK, f'{n}.{eng}')
        shutil.rmtree(d, ignore_errors=True)
        os.makedirs(d)
        shutil.copy(os.path.join(HERE, n + '.sv'), d)
        env = {'TMPDIR': WORK, 'CARCILATOR_TARGET_DIR': os.path.join(WORK, 'rtpool')}
        args = [BIN, '--binary', '--timing', '-Mdir', 'obj', n + '.sv']
        if eng == 'interp':
            args.insert(1, '--interp')
        else:
            env['CARCILATOR_CODEGEN'] = 'native-only'
        rc, out = run(args, d, env)
        exe = [f for f in os.listdir(os.path.join(d, 'obj')) if re.fullmatch(r'V[A-Za-z0-9_]+', f)] if os.path.isdir(os.path.join(d, 'obj')) else []
        if rc != 0 or not exe:
            verdicts.append((eng, 'red', 'compile/elaboration failed: ' + (out.strip().splitlines() or [''])[0][:100]))
            continue
        rc, out = run([os.path.join(d, 'obj', exe[0])], d, {})
        got = [l for l in out.split('\n') if re.match(r'(PASS|FAIL|MON) ', l)]
        if got == gold and rc == 0:
            verdicts.append((eng, 'green', ''))
        else:
            bad = [l for l in got if l not in gold][:2] or ['missing/extra lines']
            verdicts.append((eng, 'red', '; '.join(bad)[:100]))
    for eng, v, det in verdicts:
        print(f'{n}\t{eng}\t{v}\t{det}')
    if all(v == 'green' for _, v, _ in verdicts):
        any_green_both = True
sys.exit(1 if any_green_both else 0)
