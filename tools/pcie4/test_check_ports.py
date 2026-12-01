#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the shell of every sample config, check its ports and tie-offs (check_ports.py), and show that the tie-off check can
fail: a deleted tie, a tie of the wrong width, a header entry that is not tied, an unread input missing from the header and a
core port of the wrong width are each reported. Usage: test_check_ports.py <scratch dir>"""
import glob
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from check_ports import check_ties  # noqa: E402
from gen_shell import config, generate, load  # noqa: E402


def main():
    scratch = sys.argv[1]
    os.makedirs(scratch, exist_ok=True)
    n = 0
    last = None
    for cfg in sorted(glob.glob(os.path.join(HERE, 'samples', '*.json'))):
        out = os.path.join(scratch, os.path.basename(cfg) + '.sv')
        generate(cfg, out)
        _, w, lw, _, p, _, _ = config(load(cfg))
        args = [sys.executable, '-I', os.path.join(HERE, 'check_ports.py'), out, str(w), str(lw)] + (['--msix'] if p['MSIX_ENABLE'] else [])
        r = subprocess.run(args, capture_output=True, text=True)
        assert r.returncode == 0, r.stdout + r.stderr
        n += 1
        last = (out, w, lw, bool(p['MSIX_ENABLE']))
    out, w, lw, msix = last
    text = open(out).read()
    assert check_ties(out, w, lw, msix) == []
    tie = re.search(r"^  assign (\w+) = (\d+)'d0;\n", text, re.M)
    mut = {
        'deleted tie': text.replace(tie.group(0), '', 1),
        'wrong tie width': text.replace(tie.group(0), f"  assign {tie.group(1)} = {int(tie.group(2)) + 1}'d0;\n", 1),
        'header names an untied port': text.replace('// Outputs tied to their PG213 reset value (0):\n',
                                                    '// Outputs tied to their PG213 reset value (0):\n//   user_lnk_up                        bogus\n', 1),
        'unread input not listed': re.sub(r'^//   sys_clk_gt .*\n', '', text, count=1, flags=re.M),
        'core port width': re.sub(r'(input wire) \[\d+:0\] (s_axis_cc_tdata)', r'\1 [3:0] \2', text, count=1),
    }
    for what, t in mut.items():
        assert t != text, f'mutation {what} changed nothing'
        bad = os.path.join(scratch, 'bad.sv')
        open(bad, 'w').write(t)
        errs = check_ties(bad, w, lw, msix)
        assert errs, f'tie-off check did not notice: {what}'
        print(f'test_check_ports: {what}: caught ({errs[0][:90]})')
    # MSI-X BIR names: BAR_0, and BAR_5:4 for a 64-bit BAR pair (the BIR is the lower BAR; digit-stripping read it as 54)
    base = load(os.path.join(HERE, 'samples', 'pcie4_w64.json'))
    for name, want in (('BAR_0', 0), ('BAR_2', 2), ('BAR_1:0', 0), ('BAR_3:2', 2), ('BAR_5:4', 4)):
        c = dict(base, pf0_msix_enabled='true', PF0_MSIX_CAP_TABLE_BIR=name, PF0_MSIX_CAP_PBA_BIR=name)
        p = config(c)[4]
        assert (p['MSIX_TABLE_BIR'], p['MSIX_PBA_BIR']) == (want, want), f'BIR {name}: {p["MSIX_TABLE_BIR"]}, {p["MSIX_PBA_BIR"]}, want {want}'
    print('test_check_ports: MSI-X BIR names BAR_0 / BAR_2 / BAR_1:0 / BAR_3:2 / BAR_5:4 parsed')
    print(f'test_check_ports: {n} sample shells: ports and tie-offs OK; {len(mut)} mutations caught')


if __name__ == '__main__':
    main()
