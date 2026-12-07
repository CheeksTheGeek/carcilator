#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Re-check a generated F-tile shell against docs/ref/intel_ftile_ports.md (tools/ftile/ports.py): the shell's port list (name, direction,
width, order) is the table's for the mode; every output is exactly one of core-driven, shell-generated or tied; the header's tie list
and unread-input list are exactly the tied outputs and the inputs the core does not take; core ports are table ports of the same
direction and width; the shell is also compared with the committed docs/ref/intel_ftile_ports.md.

Usage: check_ports.py <shell.sv> <x16|x8>      (exit 0 = exact match; prints every difference otherwise)
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import ports as P  # noqa: E402

LINE = r'\s*(input|output|inout)\s+wire\s*(?:\[(\d+):(\d+)\])?\s*(\w+)\s*,?\s*$'


def parse_ports(body):
    out = []
    for line in body.splitlines():
        m = re.match(LINE, line)
        if m:
            out.append((m.group(4), m.group(1), int(m.group(2)) - int(m.group(3)) + 1 if m.group(2) else 1))
        elif line.strip():
            raise SystemExit(f'check_ports: unparsed port line {line!r}')
    return out


def check(path, mode):
    text = open(path).read()
    errs = []
    sriov = 'p0_vf_err_poisonedwrreq_s0_o' in text
    cii = 'p0_cii_req_o' in text
    rp = 'p0_int_status_o' in text
    hp = 'p0_sys_atten_button_pressed_i' in text
    roles = None
    m_roles = re.search(r'^// Port roles: ((?:ep|rp|up|dn)(?: (?:ep|rp|up|dn))*)', text, re.M)
    if m_roles:
        roles = m_roles.group(1).split()
        rp = roles[0] == 'rp'
    # the optional groups the configuration enabled: seen on a port whose role does not have them anyway (a TLP Bypass port always has the abort output)
    probe_ports = [k for k in range(len(P.BIF[mode])) if roles is None or roles[k] not in P.BP_ROLES] or [0]
    shell_ports = next((m[1] for m in re.findall(r'^module\s+(\w+)\s*\((.*?)\);', text, re.S | re.M) if not re.search(r'_core(_p\d)?$', m[0])), '')   # (the ports of the shell itself: the foreign modules name the union of the roles' ports)
    opt = tuple(g for g, probe in (('abort', 'rx_st_tlp_abort_o'), ('parity', 'rx_par_err_o')) if any(re.search(r'\bp%d_%s\b' % (k, probe), shell_ports) for k in probe_ports))
    if re.search(r'\bxcvr_reconfig_clk\b', shell_ports):
        opt += ('phyrc',)   # (shared ports of the PHY reconfiguration interface, Tbl 5-22: no p<k>_ prefix)
    want = [(n, d, w) for n, d, w, _ in P.ports(mode, sriov, False, cii, rp, hp, False, roles, opt)]
    mods = [m for m in re.findall(r'^module\s+(\w+)\s*\((.*?)\);', text, re.S | re.M) if not re.search(r'_core(_p\d)?$', m[0])]
    if len(mods) != 1:
        return [f'expected one shell module, found {[m[0] for m in mods]}']
    got = parse_ports(mods[0][1])
    if len(got) != len(want):
        errs.append(f'{len(got)} ports, the table has {len(want)}')
    for k, (g, t) in enumerate(zip(got, want)):
        if g != t:
            errs.append(f'port {k}: shell {g}, table {t}')
    table = {n: (d, w) for n, d, w in want}
    own_wires = set(re.findall(r'^  wire(?: \[\d+:0\])? (\w+)(?: = \d+\'d0)?;', text, re.M))
    cores = re.findall(r'^module\s+\w+_core(?:_p\d)?\s*#\(.*?\)\s*\((.*?)\);', text, re.S | re.M)
    if not cores:
        return errs + ['no foreign core module']
    nports = len(P.BIF[mode])
    if len(cores) != nports:
        errs.append(f'{len(cores)} foreign core module(s), the mode has {nports} port(s)')
    cports = {}
    for body in cores:
        for n, d, w in parse_ports(body):
            if n in cports and n not in ('coreclkout_hip', 'sys_reset_n'):
                errs.append(f'core port {n} is on two foreign modules')
            cports[n] = (d, w)
    for n, (d, w) in cports.items():
        if n in ('coreclkout_hip', 'sys_reset_n'):
            continue
        if n not in table and n in own_wires:
            continue  # a wire of its own in the shell (a port of the foreign module this port's role / controller does not have): see gen_shell.py
        if n not in table:
            errs.append(f'core port {n} is not a port of the table')
        elif table[n] != (d, w):
            errs.append(f'core port {n} is {d} [{w}] but the table has {table[n][0]} [{table[n][1]}]')
    ties = {m.group(1): int(m.group(2)) for m in re.finditer(r"^\s*assign\s+(\w+)\s*=\s*(\d+)'d0;", text, re.M)}
    sv_out = {'coreclkout_hip'} | {f'p{k}_pin_perst_n' for k in range(nports)}
    # the RX byte parity outputs (optional group `parity`): generated in the shell, bit i = XOR of byte i of the bus they cover
    if 'parity' in opt:
        for k in range(nports):
            for par, bus in P.PARITY_OF.items():
                par, bus = f'p{k}_{par[3:]}', f'p{k}_{bus[3:]}'
                if par not in table or par in cports:   # (driven by the core: `parity_enabled`)
                    continue
                sv_out.add(par)
                if not re.search(r'assign\s+' + par + r'\[i\]\s*=\s*\^' + bus + r'\[8\*i \+: 8\];', text):
                    errs.append(f'{par} is not generated as the byte parity of {bus}')
                if table[par][1] * 8 != table[bus][1]:
                    errs.append(f'{par} has {table[par][1]} bits, {bus} has {table[bus][1]} (one parity bit per byte)')
    for n, (d, w) in table.items():
        if d != 'output':
            continue
        kinds = [n in cports and cports[n][0] == 'output', n in sv_out, n in ties]
        if sum(kinds) != 1:
            errs.append(f'output {n}: ' + ('driven by nothing' if sum(kinds) == 0 else 'driven more than once'))
        if n in ties and ties[n] != w:
            errs.append(f'tie of {n} is {ties[n]} bits, the port has {w}')
    for n in ties:
        if n not in table or table[n][0] != 'output':
            errs.append(f'{n} is tied but is not an output of the table')
    hdr = text.split('`timescale', 1)[0]
    if '// Outputs tied to 0:' in hdr and '// Inputs not read:' in hdr:
        tied_h = set(re.findall(r'^//   (\w+)\s+\S', hdr.split('// Inputs not read:')[0].split('// Outputs tied to 0:')[1], re.M))
        unread_h = set(re.findall(r'^//   (\w+)\s+\S', hdr.split('// Inputs not read:')[1], re.M))
    else:
        tied_h, unread_h = set(), set()
        errs.append('header lists missing')
    if tied_h != set(ties):
        errs.append(f'header tie list differs from the assigns: only in header {sorted(tied_h - set(ties))}, only assigned {sorted(set(ties) - tied_h)}')
    sv_in = {'pin_perst_n', 'ninit_done'}
    unread = {n for n, (d, _) in table.items() if d == 'input' and not (n in cports and cports[n][0] == 'input') and n not in sv_in}
    if unread_h != unread:
        errs.append(f'header unread-input list differs from the core inputs: only in header {sorted(unread_h - unread)}, only unread {sorted(unread - unread_h)}')
    return errs


def main():
    if len(sys.argv) != 3 or sys.argv[2] not in P.MODES:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    errs = check(sys.argv[1], sys.argv[2])
    root = os.path.join(HERE, '..', '..')
    md = open(os.path.join(root, 'docs', 'ref', 'intel_ftile_ports.md')).read()
    if md != P.gen_ports_md():
        errs.append('docs/ref/intel_ftile_ports.md is stale against tools/ftile/ports.py')
    for e in errs:
        print(f'check_ports: {sys.argv[1]}: {e}')
    if errs:
        raise SystemExit(1)
    print(f'check_ports: {sys.argv[1]}: ports match the table ({sys.argv[2]}); tie-offs and unread inputs agree')


if __name__ == '__main__':
    main()
