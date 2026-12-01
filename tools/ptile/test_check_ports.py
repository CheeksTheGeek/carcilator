#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Self-test of gen_shell.py + check_ports.py: every sample's generated shell passes the re-check, and each mutation of the shell text
(a dropped port, a changed width, a flipped direction, a dropped tie, a duplicated tie, a swapped pair) is caught.
Usage: test_check_ports.py <scratch dir>"""
import glob
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import check_ports  # noqa: E402
import gen_shell  # noqa: E402


def main():
    scratch = sys.argv[1]
    os.makedirs(scratch, exist_ok=True)
    caught = 0
    for cfg in sorted(glob.glob(os.path.join(HERE, 'samples', '*.json'))):
        out = os.path.join(scratch, os.path.basename(cfg)[:-5] + '.sv')
        name, mode = gen_shell.generate(cfg, out)
        assert not check_ports.check(out, mode), check_ports.check(out, mode)
        text = open(out).read()
        lines = text.split('\n')
        i_port = next(i for i, l in enumerate(lines) if l.startswith(f'module {name} ('))
        mutants = {
            'drop a port': lambda ls: ls[:i_port + 3] + ls[i_port + 4:],
            'change a width': lambda ls: [l.replace('wire [255:0] p0_rx_st_hdr_o', 'wire [254:0] p0_rx_st_hdr_o').replace('wire [127:0] p0_rx_st_hdr_o', 'wire [126:0] p0_rx_st_hdr_o') for l in ls],
            'flip a direction': lambda ls: [l.replace('output wire p0_link_up_o', 'input wire p0_link_up_o') for l in ls],
            'drop a tie': lambda ls: [l for l in ls if not l.startswith('  assign p0_serr_out_o')],
            'duplicate a tie': lambda ls: ls[:-1] + ["  assign p0_link_up_o = 1'd0;"] + ls[-1:],
            'swap two ports': lambda ls: ls[:i_port + 1] + [ls[i_port + 2], ls[i_port + 1]] + ls[i_port + 3:],
            'drop a header tie entry': lambda ls: [l for l in ls if not l.startswith('//   p0_serr_out_o')],
        }
        if 'p0_rx_st_data_par_o' in text:
            # the optional byte parity group: the generated parity must be the XOR of its own bus, bit per byte
            mutants['drop a parity generate'] = lambda ls: re.sub(r'  generate for \(genvar i = 0; i < \d+; i = i \+ 1\) begin : g_p0_rx_st_hdr_par_o\n.*?\n  end endgenerate\n', '', '\n'.join(ls), flags=re.S).split('\n')
            mutants['parity of the wrong bus'] = lambda ls: [l.replace('= ^p0_rx_st_data_o[', '= ^p0_rx_st_hdr_o[') for l in ls]
            mutants['parity tied instead of generated'] = lambda ls: [l for l in ls if 'g_p0_rx_st_data_par_o' not in l and 'assign p0_rx_st_data_par_o[i]' not in l] + ["  assign p0_rx_st_data_par_o = 64'd0;"]
            mutants['drop the parity error tie'] = lambda ls: [l for l in ls if not l.startswith('  assign p0_rx_par_err_o')]
        if 'p1_link_up_o' in text:
            mutants['rename a port of Port 1'] = lambda ls: [l.replace('p1_link_up_o', 'p9_link_up_o') for l in ls]
            mutants['drop the second foreign core'] = lambda ls: re.sub(r'module \w+_core_p1\s*#\(.*?endmodule', '', '\n'.join(ls), flags=re.S).split('\n')
        for k, m in mutants.items():
            mp = out + '.mut'
            open(mp, 'w').write('\n'.join(m(lines)))
            errs = check_ports.check(mp, mode)
            assert errs, f'{os.path.basename(cfg)}: mutation "{k}" was not caught'
            caught += 1
    print(f'test_check_ports: {len(glob.glob(os.path.join(HERE, "samples", "*.json")))} samples pass, {caught} mutations caught')


if __name__ == '__main__':
    main()
