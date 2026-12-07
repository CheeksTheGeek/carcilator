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
            'drop a tie': lambda ls: [l for l in ls if not l.startswith('  assign p0_hip_enter_err_mode_o')],
            'duplicate a tie': lambda ls: ls[:-1] + ["  assign p0_link_up_o = 1'd0;"] + ls[-1:],
            'swap two ports': lambda ls: ls[:i_port + 1] + [ls[i_port + 2], ls[i_port + 1]] + ls[i_port + 3:],
            'drop a header tie entry': lambda ls: [l for l in ls if not l.startswith('//   p0_hip_enter_err_mode_o')],
        }
        if 'p0_rx_st_data_par_o' in text and 'g_p0_rx_st_data_par_o' in text:   # (shell-generated parity; the core-driven parity of `parity_enabled` has its own rules)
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
    # mixed per-port roles are refused (the guide has the Port Mode as one parameter of the IP: R-tile 5.1, F-tile Tbl 10 / 5.1), and a role the mode does not have too
    import json
    cfg = json.load(open(os.path.join(HERE, 'samples', 'ptile_4x4_hp.json')))
    cfg['ftile_port_mode'] = 'root_port'
    for k, v in (('port1_ftile_port_mode', 'endpoint'), ('port1_ftile_port_mode', 'root_port')):
        c = dict(cfg)
        c[k] = v if cfg.get('ftile_port_mode') != v else 'endpoint' if v == 'root_port' else 'root_port'
        t = os.path.join(scratch, 'mixed_roles.json')
        json.dump(c, open(t, 'w'))
        try:
            gen_shell.generate(t, os.path.join(scratch, 'mixed_roles.sv'))
        except SystemExit as e:
            assert 'Port Mode is one parameter' in str(e), e
            caught += 1
        else:
            raise AssertionError(f'a mixed role {k} = {c[k]} was accepted')
    # TLP Bypass (guide 3.3, Tbl 41): the topologies and the roles, and what a Bypass port does not have
    U, D = 'tl_bypass_upstream', 'tl_bypass_downstream'
    base = {k: v for k, v in cfg.items() if k not in ('hot_plug_enabled', 'ftile_port_mode')}
    refused = [
        ({'ftile_mode': '4x4', 'ftile_port_mode': U, 'port1_ftile_port_mode': D}, 'Tbl 41 has x16 UP | DN'),                   # x4x4x4x4 mixed
        ({'ftile_mode': 'x8', 'ftile_port_mode': U}, 'Tbl 41 has x16 UP | DN'),                                                # a single x8 is not a Bypass topology
        ({'ftile_mode': '2x8', 'ftile_port_mode': D, 'port1_ftile_port_mode': U}, 'Tbl 41 has x16 UP | DN'),                 # DN/UP is not in Tbl 41
        ({'ftile_mode': '2x8', 'ftile_port_mode': D, 'port1_ftile_port_mode': 'endpoint'}, 'only next to an Upstream port of the x8x8 mode'),       # Tbl 41 / 85: the Endpoint is next to an Upstream port only
        ({'ftile_mode': '2x8', 'ftile_port_mode': 'endpoint', 'port1_ftile_port_mode': D}, 'only next to an Upstream port of the x8x8 mode'),
        ({'ftile_mode': '4x4', 'ftile_port_mode': U, 'port1_ftile_port_mode': 'endpoint'}, 'Tbl 41 has x16 UP | DN'),                              # no Endpoint in x4x4x4x4
        ({'ftile_mode': '4x4', 'ftile_port_mode': U, 'port1_ftile_port_mode': 'root_port'}, 'cannot be mixed with Endpoint / Root Port ports'),
        ({'ftile_mode': 'x16', 'ftile_port_mode': D, 'hot_plug_enabled': 'true'}, 'hot plug interface is Root Port only'),
        ({'ftile_mode': 'x16', 'ftile_port_mode': U, 'pf_count': 2, 'vf_count_pf0': 2}, 'no SR-IOV'),
        ({'ftile_mode': '2x8', 'ftile_port_mode': 'endpoint', 'port1_ftile_port_mode': U, 'port0_pf_count': 2, 'port0_vf_count_pf0': 2}, 'no SR-IOV and no CII on any port'),   # the Endpoint port next to a Bypass port
        ({'ftile_mode': '2x8', 'ftile_port_mode': U, 'port1_ftile_port_mode': 'endpoint', 'cii_enabled': 'true'}, 'no SR-IOV and no CII'),
        ({'ftile_mode': 'x16', 'ftile_port_mode': 'sideways'}, 'want one of'),
    ]
    for over, why in refused:
        c = dict(base)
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
    E = 'endpoint'
    for mode, roles in (('x16', [U]), ('x16', [D]), ('2x8', [U, U]), ('2x8', [U, D]), ('2x8', [D, D]), ('2x8', [E, U]), ('2x8', [U, E]), ('4x4', [U] * 4), ('4x4', [D] * 4)):
        c = dict(base)
        c['ftile_mode'] = mode
        c['ftile_port_mode'] = roles[0]
        for k, r in enumerate(roles):
            c[f'port{k}_ftile_port_mode'] = r
        t = os.path.join(scratch, 'bp_ok.json')
        json.dump(c, open(t, 'w'))
        out = os.path.join(scratch, 'bp_ok.sv')
        name, m = gen_shell.generate(t, out)
        assert not check_ports.check(out, m), check_ports.check(out, m)
        assert gen_shell.roles_of(c, mode) == ['up' if r == U else 'ep' if r == E else 'dn' for r in roles]
        caught += 1
    print(f'test_check_ports: {len(glob.glob(os.path.join(HERE, "samples", "*.json")))} samples pass, {caught} mutations caught')


if __name__ == '__main__':
    main()
