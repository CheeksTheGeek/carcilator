#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Source mutation run of the RISC-V debug rule checker (crates/riscv-debug/src/checker.rs).

Every comparison, boolean connective, boolean literal and negation in the rule code (the `impl Checker` part of the file) is mutated one at
a time (== <-> !=, < -> <=, <= -> <, > -> >=, >= -> >, && <-> ||, true <-> false, `!x` -> `x`); the whole riscv-debug test suite
(`cargo test -p riscv-debug`, which contains the per-rule negatives, the clean scenarios and the debugger tests) runs against each mutant.
Status: `killed` (a test failed), `timeout` (killed by the time limit: an endless loop is a detection), `unviable` (does not compile),
`survived` (all tests pass). Output TSV: id, line, operator, status, first failing test, source line. Survivors are classified by hand in
docs/ref/riscv-debug/mutation.md; the run is reproducible: `tools/riscv-debug/mutate.py <out.tsv> [--jobs N] [--cores 1-15,17-31]`.

CARGO_TARGET_DIR is not used: every worker has a private copy of the crate and its own target directory under /mnt/bulk/carc-target/rvdbg3-mut.
"""
import os, re, shutil, subprocess, sys, concurrent.futures as cf, threading

HERE = os.path.abspath(os.path.dirname(os.path.abspath(__file__)) + '/../..')
WORK = os.environ.get('RVDBG_MUT_WORK', '/mnt/bulk/carc-scratch-models/rvdbg3/mut')
TARGETS = os.environ.get('RVDBG_MUT_TARGETS', '/mnt/bulk/carc-target/rvdbg3-mut')
SRC = HERE + '/crates/riscv-debug'
FILE = 'src/checker.rs'


def parse_cores(s):
    out = []
    for part in s.split(','):
        if '-' in part:
            a, b = part.split('-')
            out += list(range(int(a), int(b) + 1))
        else:
            out.append(int(part))
    return out


def mask_strings(line):
    """Replace the contents of string literals and char literals with spaces (same length), cut the line comment."""
    out, i, n = [], 0, len(line)
    while i < n:
        c = line[i]
        if c == '"':
            j = i + 1
            while j < n and line[j] != '"':
                j += 2 if line[j] == '\\' else 1
            out.append('"' + ' ' * (j - i - 1) + '"')
            i = j + 1
        elif c == "'" and i + 2 < n and (line[i + 2] == "'" or (line[i + 1] == '\\' and line[i + 3:i + 4] == "'")):
            j = line.index("'", i + 2)
            out.append("'" + ' ' * (j - i - 1) + "'")
            i = j + 1
        elif line.startswith('//', i):
            break
        else:
            out.append(c)
            i += 1
    return ''.join(out)


OPS = [
    (re.compile(r'(?<![=!<>])==(?!=)'), '==', '!='),
    (re.compile(r'!='), '!=', '=='),
    (re.compile(r'(?<=[\w\)\]] )<=(?= [\w\(])'), '<=', '<'),
    (re.compile(r'(?<=[\w\)\]] )>=(?= [\w\(])'), '>=', '>'),
    (re.compile(r'(?<=[\w\)\]] )<(?= [\w\(])'), '<', '<='),
    (re.compile(r'(?<=[\w\)\]] )>(?= [\w\(])'), '>', '>='),
    (re.compile(r'&&'), '&&', '||'),
    (re.compile(r'\|\|'), '||', '&&'),
    (re.compile(r'\btrue\b'), 'true', 'false'),
    (re.compile(r'\bfalse\b'), 'false', 'true'),
    (re.compile(r'(?<![\w!])!(?=[\w\(\*&])'), '!', ''),
]


def mutants():
    lines = open(SRC + '/' + FILE).read().split('\n')
    # the rule code starts at `impl Checker`; the data tables above it (Rule enum, names, sources) are not mutated
    start = next(i for i, l in enumerate(lines) if l.startswith('impl Checker'))
    end = len(lines)
    for i, l in enumerate(lines):
        if l.startswith('#[cfg(test)]'):
            end = i
            break
    out = []
    for i in range(start, end):
        raw = lines[i]
        if raw.lstrip().startswith(('//', '#[')):
            continue
        m = mask_strings(raw)
        for rx, a, b in OPS:
            for mt in rx.finditer(m):
                s, e = mt.span()
                # `format!`-like macros and generics are not matched by the operator regexes; skip a `!` that begins a macro name or `!=`
                if a == '!' and (m[s + 1:s + 2] == '=' or m[s - 1:s] in ('=', )):
                    continue
                new = raw[:s] + b + raw[e:]
                out.append((len(out), i + 1, f'{a}->{b or "(del)"}', new))
        # a `&&` operand of a let-chain (`if let Some(x) = y && cond`) cannot become `||` (does not compile): negate the operand instead
        mm = re.match(r'^(\s*)&& (?!let )(.*?)( \{)?$', m)
        if mm and not raw.lstrip().startswith('&&&'):
            cond = raw.strip()[3:]
            brace = ' {' if cond.endswith(' {') else ''
            cond = cond[:-2] if brace else cond
            out.append((len(out), i + 1, '&&-operand->!(operand)', f'{mm.group(1)}&& !({cond}){brace}'))
    return lines, out


def setup(w):
    d = f'{WORK}/w{w}'
    os.makedirs(d, exist_ok=True)
    # the same layout as the repository: the catalogue test reads ../../docs/ref/riscv-debug/rules.md
    os.makedirs(f'{d}/crates', exist_ok=True)
    if os.path.exists(f'{d}/crates/riscv-debug'):
        shutil.rmtree(f'{d}/crates/riscv-debug')
    # copy_function=shutil.copy: the copies get a fresh mtime (copy2 keeps the old one, and cargo then trusts a stale artifact of an earlier mutant)
    shutil.copytree(SRC, f'{d}/crates/riscv-debug', ignore=shutil.ignore_patterns('target'), copy_function=shutil.copy)
    for link, target in (('crates/periph', '/crates/periph'), ('docs', '/docs')):
        if not os.path.exists(f'{d}/{link}'):
            os.symlink(HERE + target, f'{d}/{link}')
    shutil.copy(HERE + '/Cargo.lock', f'{d}/Cargo.lock')
    with open(f'{d}/Cargo.toml', 'w') as f:
        f.write('[workspace]\nresolver = "3"\nmembers = ["crates/riscv-debug", "crates/periph"]\n\n[workspace.package]\nedition = "2024"\nversion = "0.1.0"\n\n'
                '[profile.dev]\nopt-level = 1\ndebug = 0\n[profile.test]\nopt-level = 1\ndebug = 0\n')
    return d


def run_tests(d, w, cpu, timeout):
    env = dict(os.environ, CARGO_TARGET_DIR=f'{TARGETS}/w{w}', CARGO_INCREMENTAL='0', TMPDIR=f'{WORK}/tmp{w}')
    os.makedirs(env['TMPDIR'], exist_ok=True)
    try:
        r = subprocess.run(['taskset', '-c', cpu, 'cargo', 'test', '--offline', '-j2', '-p', 'riscv-debug'], cwd=d, env=env, capture_output=True,
                           text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return 'timeout', ''
    if r.returncode == 0:
        return 'survived', ''
    if 'error[E' in r.stderr or 'error: could not compile' in r.stderr:
        return 'unviable', ''
    fails = re.findall(r'test (\S+) \.\.\. FAILED', r.stdout)
    return 'killed', ' '.join(fails[:3]) or f'exit{r.returncode}'


def main():
    out = sys.argv[1]
    cores = parse_cores('1-15,17-31')
    jobs = 4
    for i, a in enumerate(sys.argv):
        if a == '--jobs':
            jobs = int(sys.argv[i + 1])
        if a == '--cores':
            cores = parse_cores(sys.argv[i + 1])
    lines, ms = mutants()
    only = os.environ.get('RVDBG_MUT_ONLY')  # regex on "<line>:<op>": run only the matching mutants (the result ids are the full run's)
    if only:
        ms = [m for m in ms if re.search(only, f'{m[1]}:{m[2]}')]
    limit = os.environ.get('RVDBG_MUT_LIMIT')
    if limit:
        ms = ms[:int(limit)]
    print(f'{len(ms)} mutants, {jobs} workers', flush=True)
    dirs = [setup(w) for w in range(jobs)]
    # baseline: the unmutated crate must pass (and primes the target directory)
    base = [None] * jobs

    def prime(w):
        base[w] = run_tests(dirs[w], w, f'{cores[2 * w]},{cores[2 * w + 1]}', 3000)

    with cf.ThreadPoolExecutor(jobs) as ex:
        list(ex.map(prime, range(jobs)))
    if any(b[0] != 'survived' for b in base):
        sys.exit(f'the unmutated crate does not pass: {base}')
    lock = threading.Lock()
    results = {}
    free = list(range(jobs))

    def work(m):
        with lock:
            w = free.pop()
        try:
            idx, ln, op, new = m
            path = f'{dirs[w]}/crates/riscv-debug/{FILE}'
            orig = '\n'.join(lines)
            mut = lines[:ln - 1] + [new] + lines[ln:]
            open(path, 'w').write('\n'.join(mut))
            st, by = run_tests(dirs[w], w, f'{cores[2 * w]},{cores[2 * w + 1]}', 900)
            open(path, 'w').write(orig)
            results[idx] = (idx, ln, op, st, by, lines[ln - 1].strip())
        finally:
            with lock:
                free.append(w)

    with cf.ThreadPoolExecutor(jobs) as ex:
        list(ex.map(work, ms))
    with open(out, 'w') as f:
        for k in sorted(results):
            f.write('\t'.join(str(x) for x in results[k]) + '\n')
    from collections import Counter
    print(Counter(r[3] for r in results.values()))


if __name__ == '__main__':
    main()
