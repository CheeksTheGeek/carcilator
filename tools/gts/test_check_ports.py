#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Self-test of gen_shell.py + check_ports.py: every sample's generated shell passes the re-check, and each mutation of the shell text (a dropped port, a changed width, a flipped
direction, a dropped tie, a duplicated tie, a swapped pair, a dropped header entry) is caught; a refused configuration is refused.
Usage: test_check_ports.py <scratch dir>"""
import glob
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import check_ports  # noqa: E402
import gen_shell  # noqa: E402


def main():
    scratch = sys.argv[1]
    os.makedirs(scratch, exist_ok=True)
    caught = 0
    cfgs = sorted(glob.glob(os.path.join(HERE, 'samples', '*.json')))
    for cfg in cfgs:
        out = os.path.join(scratch, os.path.basename(cfg)[:-5] + '.sv')
        name, mode = gen_shell.generate(cfg, out)
        assert not check_ports.check(out, mode), check_ports.check(out, mode)
        lines = open(out).read().split('\n')
        i_port = next(i for i, l in enumerate(lines) if l.startswith(f'module {name} ('))
        mutants = {
            'drop a port': lambda ls: ls[:i_port + 3] + ls[i_port + 4:],
            'change a width': lambda ls: [l.replace('wire [5:0] p0_ss_app_ltssmstate', 'wire [4:0] p0_ss_app_ltssmstate') for l in ls],
            'flip a direction': lambda ls: [l.replace('output wire p0_ss_app_linkup', 'input wire p0_ss_app_linkup') for l in ls],
            'drop a tie': lambda ls: [l for l in ls if not l.startswith('  assign p0_ss_app_serr')],
            'duplicate a tie': lambda ls: ls[:-1] + ["  assign p0_ss_app_linkup = 1'd0;"] + ls[-1:],
            'swap two ports': lambda ls: ls[:i_port + 1] + [ls[i_port + 2], ls[i_port + 1]] + ls[i_port + 3:],
            'drop a header tie entry': lambda ls: [l for l in ls if not l.startswith('//   p0_ss_app_serr')],
            'drop a header unread entry': lambda ls: [l for l in ls if not l.startswith('//   refclk0')],
        }
        for what, f in mutants.items():
            mp = os.path.join(scratch, 'mutant.sv')
            open(mp, 'w').write('\n'.join(f(lines)))
            try:
                bad = check_ports.check(mp, mode)
            except SystemExit:
                bad = ['unparsed']
            assert bad, f'{os.path.basename(cfg)}: "{what}" was not caught'
            caught += 1
    c = json.load(open(cfgs[0]))
    for over, why in (({'gts_mode': 'g5x8'}, 'want one of'), ({'gts_sideband_header': 'true'}, 'inline header'), ({'coreclkout_mhz': 333}, 'half period')):
        d = dict(c)
        d.update(over)
        t = os.path.join(scratch, 'refused.json')
        json.dump(d, open(t, 'w'))
        try:
            gen_shell.generate(t, os.path.join(scratch, 'refused.sv'))
        except SystemExit as e:
            assert why in str(e), (over, str(e))
            caught += 1
        else:
            raise AssertionError(f'{over} was accepted')
    print(f'test_check_ports: {len(cfgs)} samples pass, {caught} mutations / refusals caught')


if __name__ == '__main__':
    main()
