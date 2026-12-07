#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""check_ports.py must pass on the generated shell and fail, naming the port, when the shell is damaged in each way (both directions)."""
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import check_ports  # noqa: E402


def gen(config):
    with tempfile.NamedTemporaryFile('w', suffix='.sv', delete=False, dir=os.environ.get('TMPDIR', '/mnt/bulk/carc-scratch-models/memshell/tmp')) as f:
        name = f.name
    subprocess.check_call([sys.executable, '-I', os.path.join(HERE, 'gen_shell.py'), config, '-o', name])
    return name


def main():
    p = gen('versal_x72_axi')
    text = open(p).read()
    bad, n = check_ports.check(p, 'versal_x72_axi')
    assert bad == [] and n >= 70, (bad, n)
    cases = {
        'missing port': lambda t: re.sub(r'  output s_axi_awready,\n', '', t, 1),
        'extra port': lambda t: t.replace('  output ui_clk,\n', '  output ui_clk,\n  output surprise,\n', 1),
        'wrong direction': lambda t: t.replace('  input aresetn,', '  output aresetn,', 1),
        'wrong width': lambda t: t.replace('input [31:0] s_axi_awaddr', 'input [30:0] s_axi_awaddr', 1),
        'wrong dram width': lambda t: t.replace('inout [71:0] c0_ddr4_dq', 'inout [63:0] c0_ddr4_dq', 1),
    }
    for label, f in cases.items():
        damaged = f(text)
        assert damaged != text, label
        with open(p, 'w') as fh:
            fh.write(damaged)
        bad, _ = check_ports.check(p, 'versal_x72_axi')
        assert len(bad) >= 1, f'{label}: not detected'
        print(f'  {label}: detected ({bad[0]})')
    os.unlink(p)
    print('test_check_ports: OK')


main()
