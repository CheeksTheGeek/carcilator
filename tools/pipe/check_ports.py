#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Every port name the foreign crate resolves (crates/pcie-pipe-carc/src/lib.rs: i("..."), o("..."), idx(init, .., "...")) is a port of
the foreign module PipePhyCore in the shells gen_shell.py writes for every lane count, data width and PCLK mode, with the right width."""
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = open(os.path.join(HERE, '..', '..', 'crates', 'pcie-pipe-carc', 'src', 'lib.rs')).read()
lane_in = set(re.findall(r'\bi\("(\w+)"\)', SRC))
lane_out = set(re.findall(r'\bo\("(\w+)"\)', SRC))
common_in = {'reset_n'}
common_out = {'chk_violations', 'chk_edges'}
assert len(lane_in) == 15 and len(lane_out) == 10, (lane_in, lane_out)
bad = 0
for lanes in (1, 4, 8, 16):
    for width in (8, 16, 32):
        for mode in ('in', 'out'):
            with tempfile.TemporaryDirectory() as d:
                out = os.path.join(d, 's.sv')
                subprocess.run([sys.executable, '-I', os.path.join(HERE, 'gen_shell.py'), '--lanes', str(lanes), '--width', str(width),
                                '--pclk-mode', mode, out], check=True)
                text = open(out).read()
                core = text[text.index('module PipePhyCore'):text.index('endmodule')]
                ports = re.findall(r'(input|output)\s+(\[\d+:0\])?\s*(\w+)', core)
                names = {n: (dr, w) for dr, w, n in ports}
                need = [(f'{n}_{l}', 'input') for l in range(lanes) for n in lane_in] + [(f'{n}_{l}', 'output') for l in range(lanes) for n in lane_out]
                need += [(n, 'input') for n in common_in] + [(n, 'output') for n in common_out]
                for n, dr in need:
                    if n not in names or names[n][0] != dr:
                        print(f'MISSING {lanes}x{width} {mode}: {dr} {n}')
                        bad += 1
                for l in range(lanes):
                    for n in ('tx_data', 'rx_data'):
                        w = names[f'{n}_{l}'][1]
                        if w != f'[{width - 1}:0]':
                            print(f'WIDTH {lanes}x{width} {mode}: {n}_{l} {w}')
                            bad += 1
                    k = names[f'tx_data_k_{l}'][1]
                    if (k or '') != ('' if width == 8 else f'[{width // 8 - 1}:0]') and not (width == 8 and k is None):
                        print(f'WIDTH {lanes}x{width} {mode}: tx_data_k_{l} {k}')
                        bad += 1
                if bool(re.search(r'output\s+pclk\b', text)) != (mode == 'out'):
                    print(f'PCLK direction wrong in {lanes}x{width} {mode}')
                    bad += 1
print('check_ports:', 'FAIL' if bad else 'ok (4 lane counts x 3 widths x 2 PCLK modes)')
sys.exit(1 if bad else 0)
