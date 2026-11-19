#!/usr/bin/env python3
"""LRM probe runner.  usage: run.py <carcilator-bin> <work-dir> <out.tsv> <probe.sv>...

Probe file format: optional preamble, then chunks introduced by a marker line
  //@rule <id>   positive rule: a module named r_<id with non-alnum -> _> that prints PASS/FAIL <id>
  //@neg <id>    negative rule: the chunk must be REJECTED by the compiler (any error)
  //@exp <id>    like @rule, but the rule's EXPECTED verdict is a compile error is NOT used; (reserved)
All positive chunks of a file are compiled together under a generated top; if that fails to compile (or
the run does not print a verdict for an id) each missing chunk is retried alone.
Output rows: id<TAB>mode<TAB>verdict<TAB>detail     (mode = interp|native)
"""
import os, re, subprocess, sys, shutil

BIN, WORK, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
FILES = sys.argv[4:]
HERE = os.path.dirname(os.path.abspath(__file__))
TO = int(os.environ.get('LRM_TIMEOUT', '240'))

def san(i): return re.sub(r'[^A-Za-z0-9]', '_', i)

def modname(c):
    for ln in c[2]:
        m = re.match(r'\s*(?:\(\*.*?\*\)\s*)?(?:module|program|interface)\s+(?:automatic\s+|static\s+)?(r_\w+)', ln)
        if m: return m.group(1)
    return 'r_' + san(c[1])

def split(path):
    pre, chunks, cur = [], [], None
    for ln in open(path).read().split('\n'):
        m = re.match(r'//@(rule|neg)\s+(\S+)', ln)
        if m:
            cur = [m.group(1), m.group(2), []]
            chunks.append(cur)
        elif cur is None: pre.append(ln)
        else: cur[2].append(ln)
    return '\n'.join(pre), chunks

def run(cmd, cwd, env=None, timeout=TO):
    e = dict(os.environ); e.update(env or {})
    try:
        p = subprocess.run(cmd, cwd=cwd, env=e, capture_output=True, text=True, timeout=timeout)
        return p.returncode, p.stdout + p.stderr
    except subprocess.TimeoutExpired as ex:
        return 124, 'TIMEOUT'

def simulate(mode, src, d, top='lrm_top'):
    os.makedirs(d, exist_ok=True)
    f = os.path.join(d, 'p.sv'); open(f, 'w').write(src)
    inc = ['-I' + HERE]
    env = {}
    cmd = [BIN] + (['--interp'] if mode == 'interp' else []) + ['--binary', '--four-state', '-Wno-fatal', '--top-module', top, *inc, f]
    if mode == 'native':
        env = {'CARCILATOR_CODEGEN': 'native-only', 'CARCILATOR_TARGET_DIR': os.path.join(WORK, 'rtpool')}
    rc, o = run(cmd, d, env)
    if rc != 0: return rc, o
    rc2, o2 = run([os.path.join(d, 'obj_dir', 'V' + top)], d, timeout=60)
    return rc2, o + o2

def verdicts(o):
    v = {}
    for ln in o.split('\n'):
        m = re.match(r'(PASS|FAIL) (\S+)\s*$', ln.strip())
        if not m: continue
        for key in {m.group(2), m.group(2).split('/')[0]}:
            if v.get(key) != 'FAIL': v[key] = m.group(1)
    return v

def tail(o):
    ls = [l for l in o.split('\n') if l.strip()]
    errs = [l for l in ls if 'error' in l.lower() or 'panic' in l.lower() or 'unsupported' in l.lower()]
    return ' | '.join((errs or ls)[:2])[:300].replace('\t', ' ')

rows = []
for path in FILES:
    pre, chunks = split(path)
    base = os.path.basename(path).replace('.sv', '')
    pos = [c for c in chunks if c[0] == 'rule']
    neg = [c for c in chunks if c[0] == 'neg']
    for mode in ('interp', 'native'):
        got = {}
        if pos:
            def build(cs):
                body = pre + '\n' + '\n'.join('\n'.join(c[2]) for c in cs)
                body += '\nmodule lrm_top;\n' + ''.join(f'  {modname(c)} u_{san(c[1])}();\n' for c in cs)
                body += '  initial #100000 $finish;\nendmodule\n'
                return body
            d = os.path.join(WORK, base, mode)
            rc, o = simulate(mode, build(pos), d)
            vs = verdicts(o); detail = tail(o) if rc != 0 else ''
            for c in pos:
                if c[1] in vs: got[c[1]] = (vs[c[1]].lower(), '')
            missing = [c for c in pos if c[1] not in got]
            if missing and len(missing) < len(pos) or (missing and rc != 0 and len(pos) > 1):
                for c in missing:
                    d1 = os.path.join(WORK, base, mode + '_' + san(c[1]))
                    rc1, o1 = simulate(mode, build([c]), d1)
                    v1 = verdicts(o1)
                    if c[1] in v1: got[c[1]] = (v1[c[1]].lower(), '')
                    else: got[c[1]] = ('fail', ('compile/run error: ' if rc1 else 'no verdict: ') + tail(o1))
            else:
                for c in missing: got[c[1]] = ('fail', ('compile/run error: ' if rc else 'no verdict: ') + detail)
        for c in pos:
            v, dt = got[c[1]]
            rows.append((c[1], mode, v if v in ('pass', 'fail') else 'fail', dt))
        for c in neg:
            src = pre + '\n' + '\n'.join(c[2]) + '\n'
            d = os.path.join(WORK, base, mode + '_neg_' + san(c[1]))
            os.makedirs(d, exist_ok=True)
            f = os.path.join(d, 'n.sv'); open(f, 'w').write(src)
            base_cmd = [BIN] + (['--interp'] if mode == 'interp' else []) + ['--lint-only', '-I' + HERE]
            rc, o = run(base_cmd + ['-Wno-fatal', f], d)
            if rc == 0:
                # `--lint-only` does not elaborate: errors found while lowering (elab) show only in a compile
                rc, o = run([BIN, '--interp', '--binary', '-Wno-fatal', '--top-module', 'n', '-I' + HERE, f], d)
            if rc != 0: rows.append((c[1], mode, 'pass', ''))
            else:
                rc2, o2 = run(base_cmd + [f], d)
                if rc2 != 0: rows.append((c[1], mode, 'partial', 'rejected only as a fatal-by-default warning: ' + tail(o2)))
                else: rows.append((c[1], mode, 'fail', 'accepted illegal code'))
with open(OUT, 'a') as f:
    for r in rows: f.write('\t'.join(r) + '\n')
for r in rows: print('\t'.join(r))
