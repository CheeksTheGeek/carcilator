#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""check_ports.py must pass the generated shells and fail on each mutation (width, direction, order, missing port, undriven output).
Usage: test_check_ports.py <scratch dir>"""
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
S = sys.argv[1]
os.makedirs(S, exist_ok=True)


def run(cfg, text):
    p = os.path.join(S, f'mut_{cfg}.sv')
    open(p, 'w').write(text)
    return subprocess.run([sys.executable, '-I', os.path.join(HERE, 'check_ports.py'), p, cfg], capture_output=True, text=True).returncode


bad = 0
for cfg in ('mig_x64_native', 'mig_x64_axi'):
    base = subprocess.run([sys.executable, '-I', os.path.join(HERE, 'gen_shell.py'), cfg], capture_output=True, text=True, check=True).stdout
    if run(cfg, base) != 0:
        print(f'{cfg}: unmodified shell FAILED the check')
        bad += 1
    muts = {
        'width': re.sub(r'\[63:0\] c0_ddr4_dq', '[62:0] c0_ddr4_dq', base, count=1),
        'direction': base.replace('output c0_ddr4_ui_clk,', 'input c0_ddr4_ui_clk,', 1),
        'missing port': base.replace('  output c0_ddr4_act_n,\n', '', 1),
        'undriven output': base.replace('assign c0_ddr4_ui_clk = ui;', '', 1),
    }
    lines = base.split('\n')
    i = next(k for k, l in enumerate(lines) if 'output c0_ddr4_reset_n' in l)
    lines[i], lines[i + 1] = lines[i + 1], lines[i]
    muts['order'] = '\n'.join(lines)
    for name, text in muts.items():
        if text == base:
            print(f'{cfg}: mutation {name} did not change the text')
            bad += 1
        elif run(cfg, text) == 0:
            print(f'{cfg}: mutation {name} was NOT caught')
            bad += 1
        else:
            print(f'{cfg}: mutation {name} caught')
sys.exit(1 if bad else 0)
