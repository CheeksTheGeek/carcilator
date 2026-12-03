#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Self-test of gen_shell.py + check_ports.py: every sample's generated shell passes the re-check, and each mutation of the shell text
(a dropped port, a changed width, a flipped direction, a dropped tie, a duplicated tie, a swapped pair) is caught.
Usage: test_check_ports.py <scratch dir>"""
import glob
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
    for cfg in sorted(glob.glob(os.path.join(HERE, 'samples', '*.json'))):
        out = os.path.join(scratch, os.path.basename(cfg)[:-5] + '.sv')
        name, mode = gen_shell.generate(cfg, out)
        assert not check_ports.check(out, mode), check_ports.check(out, mode)
        text = open(out).read()
        lines = text.split('\n')
        i_port = next(i for i, l in enumerate(lines) if l.startswith(f'module {name} ('))
        mutants = {
            'drop a port': lambda ls: ls[:i_port + 3] + ls[i_port + 4:],
            'change a width': lambda ls: [l.replace('wire [127:0] p0_rx_st0_hdr_o', 'wire [126:0] p0_rx_st0_hdr_o') for l in ls],
            'flip a direction': lambda ls: [l.replace('output wire p0_link_up_o', 'input wire p0_link_up_o') for l in ls],
            'drop a tie': lambda ls: [l for l in ls if not l.startswith('  assign tx_p_out')],
            'duplicate a tie': lambda ls: ls[:-1] + ["  assign p0_link_up_o = 1'd0;"] + ls[-1:],
            'swap two ports': lambda ls: ls[:i_port + 1] + [ls[i_port + 2], ls[i_port + 1]] + ls[i_port + 3:],
            'drop a header tie entry': lambda ls: [l for l in ls if not l.startswith('//   tx_p_out')],
        }
        for k, m in mutants.items():
            mp = out + '.mut'
            open(mp, 'w').write('\n'.join(m(lines)))
            errs = check_ports.check(mp, mode)
            assert errs, f'{os.path.basename(cfg)}: mutation "{k}" was not caught'
            caught += 1
    # mixed per-port roles are refused (the guide has the Port Mode as one parameter of the IP: R-tile 5.1, P-tile Tbl 10 / 5.1), and a role the mode does not have too
    import json
    cfg = json.load(open(os.path.join(HERE, 'samples', 'rtile_4x4_rp.json')))
    for k, v in (('port1_rtile_port_mode', 'endpoint'), ('port1_rtile_port_mode', 'root_port')):
        c = dict(cfg)
        c[k] = v if cfg.get('rtile_port_mode') != v else 'endpoint' if v == 'root_port' else 'root_port'
        t = os.path.join(scratch, 'mixed_roles.json')
        json.dump(c, open(t, 'w'))
        try:
            gen_shell.generate(t, os.path.join(scratch, 'mixed_roles.sv'))
        except SystemExit as e:
            assert 'Port Mode is one parameter' in str(e), e
            caught += 1
        else:
            raise AssertionError(f'a mixed role {k} = {c[k]} was accepted')
    # TL Bypass (guide 3.3, Tbl 42): the only topologies and the only mixed roles, and what a TL Bypass port does not have
    U, D = 'tl_bypass_upstream', 'tl_bypass_downstream'
    refused = [
        ({'rtile_port_mode': U, 'port1_rtile_port_mode': D}, 'Tbl 42 has UP/UP/UP/UP and DN/DN/DN/DN only'),      # x4/x4/x4/x4 mixed
        ({'rtile_mode': 'x8', 'rtile_port_mode': U}, 'Tbl 42 has x16'),                                            # a single x8 is not a TL Bypass topology
        ({'port1_rtile_port_mode': U}, 'cannot be mixed with Endpoint / Root Port ports'),                        # a TL Bypass port next to Root Ports
        ({'rtile_port_mode': U, 'rtile_mode': '2x8', 'ptm_enabled': 'true'}, 'PTM is Endpoint only'),
        ({'rtile_port_mode': D, 'hot_plug_enabled': 'true'}, 'no hot plug interface'),
        ({'rtile_port_mode': U, 'pf_count': 2, 'vf_count_pf0': 2, 'vf_device_id': '0xe0f0', 'vf_bar0_size': 65536}, 'no SR-IOV'),
        ({'rtile_port_mode': 'sideways'}, 'want one of'),
        ({'port5_rtile_port_mode': 'root_port'}, 'has 4 port'),
    ]
    for over, why in refused:
        c = dict(cfg)
        c.update(over)
        t = os.path.join(scratch, 'bp_refused.json')
        json.dump(c, open(t, 'w'))
        try:
            gen_shell.generate(t, os.path.join(scratch, 'bp_refused.sv'))
        except SystemExit as e:
            assert why in str(e), (over, str(e))
            caught += 1
        else:
            raise AssertionError(f'{over} was accepted')
    for mode, roles in (('x16', [U]), ('x16w', [D]), ('2x8', [U, D]), ('2x8', [D, U]), ('2x8', [U, U]), ('2x8w', [D, D]), ('4x4', [U] * 4), ('4x4w', [D] * 4)):
        c = dict(cfg)
        c['rtile_mode'] = mode
        c['rtile_port_mode'] = roles[0]
        for k, r in enumerate(roles):
            c[f'port{k}_rtile_port_mode'] = r
        t = os.path.join(scratch, 'bp_ok.json')
        json.dump(c, open(t, 'w'))
        out = os.path.join(scratch, 'bp_ok.sv')
        name, m = gen_shell.generate(t, out)
        assert not check_ports.check(out, m), check_ports.check(out, m)
        assert gen_shell.roles_of(c) == ['up' if r == U else 'dn' for r in roles]
        caught += 1
    print(f'test_check_ports: {len(glob.glob(os.path.join(HERE, "samples", "*.json")))} samples pass, {caught} mutations caught')


if __name__ == '__main__':
    main()
