#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Re-checks the generated user refresh shell (gen_shell.py versal_noc_uref) against Table 14 of PG313, in both directions, from the guide's own text extract.

Usage: check_uref_ports.py <shell.sv> [--spec PG313.txt] [--selftest]
The expected set is rebuilt HERE (not from the generator, not from the JSON) by reading the rows of "Table 14: User Refresh Port List" in the pdftotext extract:
  ref_req_*                                 -> ref_req_<c>_0               input,  1 bit   (the table gives no width; "Obsolete input - unused")
  ref_rank_en_<channel>_<controller>[3:0]   -> ref_rank_en_<c>_0 [3:0]     input
  ref_ack_<channel>_<controller>[3:0]       -> ref_ack_<c>_0 [3:0]         output
  ref_usr_port_available/cal_done           -> ref_usr_port_available, ref_usr_port_cal_done   output (two signals: Note 7 "are deasserted")
for the 2 channels (Figure 23 draws [1:0]) of 1 controller. A missing, extra, redirected or resized port is an error; the number compared is printed and must be 8.
--selftest damages a copy of the shell in five ways and requires every damage to be detected.
"""
import os
import re
import sys
import tempfile

SPEC = os.environ.get('PG313_TXT', '/mnt/ssd/carc-models-specs/vendor-new/PG313-Versal-NoC-and-Integrated-Memory-Controller.txt')
CH = 2


def table14(spec):
    lines = open(spec, errors='replace').read().split('\n')
    i = next(k for k, l in enumerate(lines) if l.startswith('Table 14: User Refresh Port List'))
    rows = []
    for ln in lines[i + 1:i + 30]:
        if ln.startswith('After DDRMC calibration'):
            break
        m = re.match(r'^\s*(ref_\S+)\s+(Obsolete input - unused|input|output)\s*$', ln)
        if m:
            rows.append((m.group(1), m.group(2)))
    return rows


def expected(spec):
    e = {}
    rows = table14(spec)
    assert len(rows) == 4, f'Table 14 has {len(rows)} rows, expected 4: {rows}'
    for name, d in rows:
        dr = 'output' if d == 'output' else 'input'
        w = re.search(r'\[(\d+):0\]$', name)
        if name == 'ref_req_*':
            for c in range(CH):
                e[f'ref_req_{c}_0'] = (dr, 1)
        elif '<channel>_<controller>' in name:
            base = name.split('_<channel>')[0]
            for c in range(CH):
                e[f'{base}_{c}_0'] = (dr, int(w.group(1)) + 1)
        elif name == 'ref_usr_port_available/cal_done':
            e['ref_usr_port_available'] = (dr, 1)
            e['ref_usr_port_cal_done'] = (dr, 1)
        else:
            raise SystemExit(f'unknown Table 14 row {name}')
    return e


def parse(path):
    text = open(path).read()
    m = re.search(r'module\s+\w+\s*#\(.*?\)\s*\((.*?)\);', text, re.S)
    got = {}
    for line in m.group(1).split('\n'):
        p = re.match(r'\s*(input|output|inout)\s*(?:\[(\d+):0\])?\s*(\w+)\s*,?\s*$', line)
        if p:
            got[p.group(3)] = (p.group(1), int(p.group(2)) + 1 if p.group(2) else 1)
    return got


def check(path, spec=SPEC):
    exp, got = expected(spec), parse(path)
    bad = []
    for n in sorted(set(exp) | set(got)):
        if n not in got:
            bad.append(f'missing port {n}')
        elif n not in exp:
            bad.append(f'extra port {n}')
        elif got[n] != exp[n]:
            bad.append(f'{n}: shell {got[n]}, guide {exp[n]}')
    return bad, len(exp)


def selftest(shell, spec):
    text = open(shell).read()
    cases = {
        'missing port': lambda t: t.replace('  output ref_usr_port_cal_done\n', '', 1).replace('ref_usr_port_available,', 'ref_usr_port_available', 1),
        'extra port': lambda t: t.replace('  input ref_req_0_0,\n', '  input ref_req_0_0,\n  input surprise,\n', 1),
        'wrong direction': lambda t: t.replace('  output [3:0] ref_ack_0_0,', '  input [3:0] ref_ack_0_0,', 1),
        'wrong width': lambda t: t.replace('input [3:0] ref_rank_en_1_0', 'input [2:0] ref_rank_en_1_0', 1),
        'renamed port': lambda t: t.replace('  output ref_usr_port_available,', '  output ref_usr_port_avail,', 1),
    }
    d = os.environ.get('TMPDIR') or tempfile.gettempdir()
    for label, f in cases.items():
        dam = f(text)
        assert dam != text, label
        with tempfile.NamedTemporaryFile('w', suffix='.sv', delete=False, dir=d) as fh:
            fh.write(dam)
            name = fh.name
        bad, _ = check(name, spec)
        os.unlink(name)
        assert bad, f'{label}: NOT detected'
        print(f'  {label}: detected ({bad[0]})')
    print('check_uref_ports selftest: OK (5 damages detected)')


if __name__ == '__main__':
    args = sys.argv[1:]
    spec = SPEC
    if '--spec' in args:
        i = args.index('--spec')
        spec = args[i + 1]
        del args[i:i + 2]
    st = '--selftest' in args
    args = [a for a in args if a != '--selftest']
    bad, n = check(args[0], spec)
    if n != 8:
        bad.append(f'{n} ports compared, expected 8')
    print(f'check_uref_ports: {n} ports compared, {len(bad)} differences')
    for b in bad:
        print('  ' + b)
    if bad:
        sys.exit(1)
    if st:
        selftest(args[0], spec)
