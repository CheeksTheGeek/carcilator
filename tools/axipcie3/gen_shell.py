#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the AXI Bridge for PCI Express Gen3 (PG194, `axi_pcie3`) shell.

Usage: gen_shell.py <config.json> <out.sv>

The module has the user's Component_Name and EXACTLY the port list of docs/ref/axipcie3/ports.md (generated from PG194 v3.0 Tables 3-8 and 10)
for the configuration: AXI data width (64 / 128 / 256 / 512), AXI address width (32..64), slave ID width, the MSI-X interface only when
the MSI-X implementation is external (`msix_external`), the serial lanes as wide as the link. The ports the guide lists only for the
DMA/Bridge Subsystem (`sys_clk`, `dma_bridge_resetn`, the Root Port interrupt vectors) and the ports it marks disabled for the Gen3 core
(`*_wuser`, `*_ruser`) do not exist. Inside: `axi_aclk` at `axisten_freq` and one `xdma_carc::XdmaCore` foreign module (the bridge engine of
crates/xdma-carc on crates/axipcie3), with the configuration as parameters. Configuration names are the Vivado parameter names of
tools/xdma/samples/xdma_bridge128.json plus `axi_addr_width`, `c_s_axi_id_width`, `msix_external` (defined here).
"""
import importlib.util
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, '..', '..')
PORTS = os.path.join(ROOT, 'docs', 'ref', 'axipcie3', 'ports.json')
FAULT_RS = os.path.join(ROOT, 'crates', 'axipcie3', 'src', 'fault.rs')

_spec = importlib.util.spec_from_file_location('xdma_gen_shell', os.path.join(ROOT, 'tools', 'xdma', 'gen_shell.py'))
xg = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(xg)

# ports of the guide that this shell does not have (see the module doc)
ABSENT = {'sys_clk', 'dma_bridge_resetn', 'interrupt_out_msi_vec0to31', 'interrupt_out_msi_vec32to63', 'axi_ctl_aclk'}
MSIX_EXT = ('cfg_interrupt_msix_',)
# tied outputs / unread inputs
TIED = {'pci_exp_txn': 'the link is inside the core', 'pci_exp_txp': 'the link is inside the core'}
UNREAD = {'refclk': 'axi_aclk is generated from axisten_freq', 'sys_clk_gt': 'no GT model', 'pci_exp_rxn': 'the link is inside the core',
          'pci_exp_rxp': 'the link is inside the core', 's_axi_awregion': 'no address decode by region', 's_axi_arregion': 'no address decode by region'}
SV_OUT = {'axi_aclk': 'free-running at axisten_freq'}


def clk_fault_index():
    s = open(FAULT_RS).read()
    allv = re.search(r'pub const ALL: &\'static \[Fault\] = &\[(.*?)\];', s, re.S).group(1)
    names = re.findall(r'Fault::(\w+)', allv)
    return names.index('ClkPeriod') + 1


def width(expr, cf):
    """Resolve a width expression of the guide ('c_s_axi_id_width-1:0', 'axi_data_width/8-1:0', '7:0', '' = 1 bit)."""
    if not expr:
        return 1
    hi, lo = expr.split(':')
    env = {'c_s_axi_id_width': cf['idw'], 'axi_addr_width': cf['aw'], 'axi_data_width': cf['bits'], 'pl_link_cap_max_link_width': cf['lw']}
    hi = hi.strip().lower()
    for k, v in env.items():
        hi = hi.replace(k, str(v))
    m = re.fullmatch(r'(\d+)(?:/(\d+))?(?:-(\d+))?', hi)  # the guide's width expressions: N, N-1, N/8-1
    if not m:
        raise SystemExit(f'gen_shell: width expression {expr!r} not understood')
    top = int(m.group(1)) // int(m.group(2) or 1) - int(m.group(3) or 0)
    return top - int(lo) + 1


def gen_config(c):
    d = dict(c)
    d['functional_mode'] = 'AXI_Bridge'
    cf, errs = xg.config(d)
    cf['aw'] = int(c.get('axi_addr_width', 32))
    cf['idw'] = int(c.get('c_s_axi_id_width', 4))
    cf['msix_ext'] = xg.truthy(c.get('msix_external', False))
    cf['rp'] = False
    if not 32 <= cf['aw'] <= 64:
        errs.append(f'axi_addr_width {cf["aw"]}: PG194 Table 11 allows 32-64')
    if cf['idw'] < 1 or cf['idw'] > 4:
        errs.append(f'c_s_axi_id_width {cf["idw"]}: the bridge engine carries 4 bits')
    # every AXI BAR window must satisfy A3-TRN-1..3 (a configuration error is not silently repaired)
    p = cf['p']
    for n in range(int(p.get('AXIBAR_NUM', 1))):
        base, high, to = p[f'AXIBAR_{n}'], p[f'AXIBAR_HIGH_{n}'], p[f'AXIBAR2PCIEBAR_{n}']
        size = high - base + 1
        if high < base or size & (size - 1) or size < 4096:
            errs.append(f'AXI BAR {n}: {base:#x}..{high:#x} is not a power-of-two aperture of at least 4 KB (A3-TRN-1)')
        elif to & (size - 1):
            errs.append(f'AXIBAR2PCIEBAR_{n} {to:#x} has bits set below the {size:#x}-byte aperture (A3-TRN-2)')
        if high >> 48:
            errs.append(f'AXI BAR {n} above 48 bits (A3-TRN-3)')
    p['GEN3'] = 1
    return cf, errs


def ports_for(cf):
    spec = json.load(open(PORTS))['ports']
    out = []
    for r in spec:
        n = r['name']
        if n in ABSENT:
            continue
        if n.startswith(MSIX_EXT) and not cf['msix_ext']:
            continue
        w = width(r['width'], cf)
        if n.startswith('pci_exp_'):
            w = cf['lw']
        if n in ('s_axi_ctl_awaddr', 's_axi_ctl_araddr'):
            w = 12
        out.append((n, r['dir'], w))
    return out


def decl(d, w):
    return f'{d} wire' + (f' [{w - 1}:0]' if w > 1 else '')


def generate(cfg_path, out_path):
    c = xg.load(cfg_path)
    cf, errs = gen_config(c)
    if errs:
        for e in errs:
            print(f'gen_shell: {cfg_path}: {e}', file=sys.stderr)
        raise SystemExit(2)
    ports = ports_for(cf)
    name, p = cf['name'], cf['p']
    # the foreign core's ports: the AXI / control / interrupt groups; everything else is tied or unread
    core_prefix = ('s_axi_', 'm_axi_', 's_axi_ctl_', 'intx_msi_', 'msi_', 'cfg_interrupt_msix_')
    core_named_out = {'axi_aresetn', 'axi_ctl_aresetn', 'interrupt_out'}
    core_named_in = {'sys_rst_n'}
    core_in, core_out, tied, unread, svo = [], [], [], [], []
    for n, d, w in ports:
        is_core = n.startswith(core_prefix) or n in core_named_out or n in core_named_in
        if d == 'output':
            if is_core:
                core_out.append((n, w))
            elif n in SV_OUT:
                svo.append((n, w))
            elif n in TIED:
                tied.append((n, w))
            else:
                sys.exit(f'gen_shell: output port {n} is unaccounted for')
        else:
            if not is_core and n not in UNREAD:
                sys.exit(f'gen_shell: input port {n} is unaccounted for')
            (core_in if is_core else unread).append((n, w))
    fidx = clk_fault_index()
    L = [f'// {name}: AXI Bridge for PCI Express Gen3 (PG194 v3.0, axi_pcie3)-shaped shell for Carcilator. GENERATED by tools/axipcie3/gen_shell.py',
         f'// from {os.path.basename(cfg_path)}; do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '//',
         f'// Configuration: {cf["bits"]}-bit AXI4, {cf["aw"]}-bit addresses, {cf["idw"]}-bit slave IDs, x{cf["lw"]} gen{cf["gen"]}, axi_aclk {cf["freq"]:g} MHz,',
         f'// {int(p.get("AXIBAR_NUM", 1))} AXI BAR(s), MSI-X {"external" if cf["msix_ext"] else "not implemented"}.',
         '// BARs: ' + ', '.join(f'BAR{i} {r} {s:#x} B' for i, (r, s) in enumerate(cf['bars'])) + '.',
         '// Behind the ports: crates/xdma-carc (XdmaCore) bridge engine on crates/axipcie3 (rules A3-*, docs/ref/axipcie3/rules.md), on the endpoint core',
         '// of crates/pcie4-carc, linked to a root-complex engine running the host program chosen with +PCIE4_HOST=<name>. +A3_FAULT=<n> injects fault n',
         '// of crates/axipcie3/src/fault.rs (n = 0: none).', '//', '// Outputs tied to 0:']
    for n, _ in tied:
        L.append(f'//   {n:<30} {TIED[n]}')
    L.append('// Inputs not read:')
    for n, _ in unread:
        L.append(f'//   {n:<30} {UNREAD[n]}')
    L += ['', '`timescale 1ps/1ps', '']
    core_ports = [('input', 'axi_aclk', 1)]
    seen = {'axi_aclk'}
    for n, w in core_in:
        if n not in seen:
            core_ports.append(('input', n, w))
            seen.add(n)
    core_ports += [('output', n, w) for n, w in core_out]
    L.append('(* carc_foreign = "xdma_carc::XdmaCore", carc_clock = "axi_aclk" *)')
    L.append(f'module {name}_core')
    L.append('#(')
    pl = list(p.items())
    for k, (pn, pv) in enumerate(pl):
        L.append(f'  parameter longint {pn} = {pv}' + (',' if k + 1 < len(pl) else ''))
    L += [')', '(']
    for k, (d, n, w) in enumerate(core_ports):
        L.append(f'  {decl(d, w)} {n}' + (',' if k + 1 < len(core_ports) else ''))
    L += [');', 'endmodule', '', f'module {name} (']
    for k, (n, d, w) in enumerate(ports):
        L.append(f'  {decl(d, w)} {n}' + (',' if k + 1 < len(ports) else ''))
    L += [');', '', f'  // axi_aclk: free-running at {cf["freq"]:g} MHz (half period {cf["half"]} ps); +A3_FAULT={fidx} stretches each half by 1 ps (rule A3-CLK-1)',
          '  integer a3_fault; reg a3_clk_fault = 1\'b0;', f'  initial begin if (!$value$plusargs("A3_FAULT=%d", a3_fault)) a3_fault = 0; a3_clk_fault = (a3_fault == {fidx}); end',
          "  reg axi_aclk_r = 1'b0;", f'  always #({cf["half"]} + (a3_clk_fault ? 1 : 0)) axi_aclk_r = ~axi_aclk_r;',
          '  assign axi_aclk = axi_aclk_r;', '', f'  {name}_core #(']
    for k, (pn, _) in enumerate(pl):
        L.append(f'    .{pn}({p[pn]})' + (',' if k + 1 < len(pl) else ''))
    L.append('  ) core (')
    for k, (d, n, w) in enumerate(core_ports):
        L.append(f'    .{n}({n})' + (',' if k + 1 < len(core_ports) else ''))
    L += ['  );', '']
    for n, w in tied:
        L.append(f"  assign {n} = {w}'d0;")
    L.append('endmodule')
    open(out_path, 'w').write('\n'.join(L) + '\n')
    return name, cf


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    n, cf = generate(sys.argv[1], sys.argv[2])
    print(f'gen_shell: {sys.argv[2]}: module {n}, {cf["bits"]}-bit, {cf["aw"]}-bit addresses')
