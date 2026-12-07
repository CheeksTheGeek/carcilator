#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the qdma-shaped queue DMA shell (docs/design/qdma-shell.md).

Usage: gen_shell.py <ip.xci | config.json> <out.sv>

The input is the user's Vivado .xci (JSON: ip_inst.parameters.component_parameters) or a flat JSON object with the same parameter
names (tools/qdma/samples/*.json). The output module has the user's IP module name (Component_Name) and EXACTLY the port list of
docs/ref/qdma_ports.md for the configuration (the table is the Vivado 2025.2 instantiation templates): the AXI data width, the DMA
interface (AXI-MM, AXI-Stream with completion, or both), SR-IOV (the `usr_flr_*` ports), descriptor bypass (the `*_byp_*` ports)
and the serial lanes as wide as the link. Inside: axi_aclk generation at axisten_freq and one `qdma_carc::QdmaCore` foreign module
(crate qdma-carc) with the configuration as parameters.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TABLE = os.path.join(HERE, '..', '..', 'docs', 'ref', 'qdma_ports.md')


def port_table(path=TABLE):
    """({variant: ...}, order, {port: (dir, {variant: width})}) from the generated table."""
    var, order, rows = [], [], {}
    for line in open(path):
        if line.startswith('| port |'):
            var = [c.strip() for c in line.strip().strip('|').split('|')[2:]]
            continue
        m = re.match(r'\|\s*`(\w+)`\s*\|\s*(input|output|inout)\s*\|(.*)\|\s*$', line)
        if m and var:
            cells = [c.strip() for c in m.group(3).split('|')]
            if len(cells) != len(var):
                raise SystemExit(f'gen_shell: {path}: row {m.group(1)} has {len(cells)} cells for {len(var)} variants')
            rows[m.group(1)] = (m.group(2), dict(zip(var, cells)))
            order.append(m.group(1))
    if not rows:
        raise SystemExit(f'gen_shell: {path}: no port rows (run tools/qdma/ports.sh)')
    return var, order, rows


def load(path):
    d = json.load(open(path))
    if isinstance(d, dict) and 'ip_inst' in d:
        cp = d['ip_inst']['parameters']['component_parameters']
        out = {}
        for k, v in cp.items():
            e = v[0] if isinstance(v, list) and v else v
            if isinstance(e, dict):
                if e.get('enabled') is False:
                    continue
                out[k.lower()] = e.get('value')
        out['component_name'] = out.get('component_name') or cp.get('Component_Name', [{}])[0].get('value')
        return out
    return {k.lower(): (v if isinstance(v, str) else json.dumps(v) if not isinstance(v, (int, float, bool)) else v) for k, v in d.items()}


def truthy(v):
    return str(v).lower() in ('true', '1', 'yes')


def hexv(v, default):
    if v is None:
        return default
    s = str(v).strip().lower()
    return int(s[2:] if s.startswith('0x') else s, 16)


def config(c):
    errs = []
    name = c.get('component_name') or 'qdma_0'
    if not re.fullmatch(r'[A-Za-z_]\w*', str(name)):
        errs.append(f'Component_Name {name!r} is not a module name')
    bits = int(str(c.get('axi_data_width', '512_bit')).split('_')[0])
    if bits not in (128, 256, 512):
        errs.append(f'axi_data_width {bits}')
    intf = str(c.get('dma_intf_sel_qdma', 'AXI_MM_and_AXI_Stream_with_Completion'))
    mm = intf in ('AXI_MM', 'AXI_MM_and_AXI_Stream_with_Completion')
    st = intf in ('AXI_Stream_with_Completion', 'AXI_MM_and_AXI_Stream_with_Completion')
    if not (mm or st):
        errs.append(f'dma_intf_sel_qdma {intf}')
    sriov = truthy(c.get('sriov_cap_enable', False))
    byp = str(c.get('dsc_byp_mode', 'None')) != 'None'
    lw = int(str(c.get('pl_link_cap_max_link_width', 'X16')).lstrip('Xx'))
    speed = str(c.get('pl_link_cap_max_link_speed', '8.0_GT/s'))
    gen = {'2.5_GT/s': 1, '5.0_GT/s': 2, '8.0_GT/s': 3, '16.0_GT/s': 4}.get(speed)
    if gen is None:
        errs.append(f'pl_link_cap_max_link_speed {speed}')
        gen = 3
    if lw not in (1, 2, 4, 8, 16):
        errs.append(f'pl_link_cap_max_link_width X{lw}')
    freq = float(c.get('axisten_freq', 250))
    half_ps = 1e6 / (2 * freq)
    if abs(half_ps - round(half_ps)) > 1e-9:
        errs.append(f'axisten_freq {freq} MHz: half period {half_ps} ps is not a whole number of ps')
    queues = int(c.get('num_queues', 512))
    vfs = [int(c.get(f'pf{i}_sriov_cap_initial_vf', 4)) if sriov else 0 for i in range(4)]
    npf = int(c.get('num_pfs', 1))
    if not 1 <= npf <= 4:
        errs.append(f'num_pfs {npf}')
    # the AXI4-Lite master BAR (BAR2): `pf0_bar2_size_qdma` in `pf0_bar2_scale_qdma` units (Kilobytes / Megabytes / Gigabytes), default 4 KB
    scale = {'kilobytes': 1 << 10, 'megabytes': 1 << 20, 'gigabytes': 1 << 30}.get(str(c.get('pf0_bar2_scale_qdma', 'Kilobytes')).lower())
    bar2_size = int(c.get('pf0_bar2_size_qdma', 4)) * (scale or 1024)
    if scale is None:
        errs.append(f"pf0_bar2_scale_qdma {c.get('pf0_bar2_scale_qdma')}")
    elif bar2_size & (bar2_size - 1):
        errs.append(f'pf0_bar2_size_qdma {bar2_size:#x} is not a power of two')
    # PG302 default BARs of PF0: BAR0 = DMA registers (64-bit, 256 KB with the MSI-X table at 0x30000), BAR2 = AXI4-Lite master (4 KB)
    p = {
        'AXI_WIDTH': bits, 'CQ_ALIGN_ADDR': 0, 'RQ_ALIGN_ADDR': 0, 'STRADDLE': 0, 'LINK_WIDTH': lw, 'LINK_GEN': gen,
        'USER_CLK_KHZ': int(round(freq * 1000)), 'CLIENT_TAG': 1,
        'VENDOR_ID': hexv(c.get('vendor_id'), 0x10ee), 'DEVICE_ID': hexv(c.get('pf0_device_id'), 0x903f),
        'SUBSYS_VENDOR_ID': hexv(c.get('pf0_subsystem_vendor_id'), 0x10ee), 'SUBSYS_ID': hexv(c.get('pf0_subsystem_id'), 0x0007),
        'CLASS_CODE': hexv(c.get('pf0_class_code_qdma', c.get('pf0_class_code')), 0x058000), 'REVISION_ID': hexv(c.get('pf0_revision_id'), 0),
        'MSI_ENABLE': 0, 'MSIX_ENABLE': 1, 'INTX_PIN': 1, 'MAX_PAYLOAD_CAP': 3, 'EXT_TAG': 1,
        'NUM_QUEUES': queues, 'QDMA_ST': int(st), 'QDMA_MM': int(mm), 'DSC_BYP': int(byp), 'SRIOV': int(sriov),
        'DMA_BAR': 0, 'LITE_BAR': 2,
        'BAR0_SIZE': 0x40000, 'BAR0_FLAGS': 1, 'BAR1_SIZE': 0, 'BAR1_FLAGS': 0, 'BAR2_SIZE': bar2_size, 'BAR2_FLAGS': 0,
        'BAR3_SIZE': 0, 'BAR3_FLAGS': 0, 'BAR4_SIZE': 0, 'BAR4_FLAGS': 0, 'BAR5_SIZE': 0, 'BAR5_FLAGS': 0,
    }
    if npf > 1 or sriov:
        # multi-function core: PFs with ARI, SR-IOV VFs (PG302: VF BAR0 = 32 KB DMA registers incl. the MSI-X table, BAR2 = 4 KB AXI4-Lite)
        p['FUNCS'] = npf
        for i in range(4):
            p[f'VF_COUNT_{i}'] = vfs[i] if i < npf else 0
        p.update({'VF_DEVICE_ID': hexv(c.get('pf0_sriov_vf_device_id'), 0xa03f), 'VF_BAR0_SIZE': 0x8000, 'VF_BAR0_FLAGS': 1, 'VF_BAR2_SIZE': 0x1000,
                  'VF_MSIX_TABLE_SIZE': 32, 'VF_MSIX_TABLE_OFFSET': 0x4000, 'VF_MSIX_PBA_OFFSET': 0x4800})
    if not 1 <= queues <= 2048:
        errs.append(f'num_queues {queues}')
    return dict(name=str(name), bits=bits, mm=mm, st=st, sriov=sriov, byp=byp, lw=lw, half=int(round(half_ps)), freq=freq, gen=gen, p=p, queues=queues), errs


def ports_for(cf, variants, order, rows):
    """[(name, dir, width)] for the configuration, in table order."""
    base = f'mm_st{cf["bits"]}'
    if base not in variants:
        raise SystemExit(f'gen_shell: no table column for {base} (have {variants})')

    def w(n, col):
        c = rows[n][1].get(col, '-')
        return None if c == '-' else int(c)

    out = []
    for n in order:
        d = rows[n][0]
        wd = w(n, base)
        if wd is None:
            # a port of an option: usr_flr_* from the SR-IOV column, *_byp_* from the bypass column (widths do not depend on the AXI width)
            if cf['sriov'] and w(n, 'mm_st512_sriov') is not None and n.startswith('usr_flr_'):
                wd = w(n, 'mm_st512_sriov')
            elif cf['byp'] and w(n, 'mm_st512_byp') is not None and '_byp_' in n:
                wd = w(n, 'mm_st512_byp')
            else:
                continue
        if not cf['mm'] and (n.startswith('m_axi_') or n.startswith('m_axil_')):
            if n.startswith('m_axi_'):
                continue
        if not cf['mm'] and re.match(r'(h2c_byp_in_mm_|c2h_byp_in_mm_)', n):
            continue  # an AXI-Stream-only IP has no memory-mapped bypass-in ports (open-nic-shell's instance of it connects none)
        if not cf['st'] and re.match(r'(m_axis_h2c_|s_axis_c2h_|axis_c2h_|h2c_byp_in_st_|c2h_byp_in_st_)', n):
            continue
        if n.startswith('pci_exp_'):
            wd = cf['lw']
        out.append((n, d, wd))
    return out


TIED = {'pci_exp_txn': 'the link is inside the core (two engines exchanging lanes in Rust)', 'pci_exp_txp': 'the link is inside the core'}
UNREAD = {
    'sys_clk': 'axi_aclk is generated from axisten_freq', 'sys_clk_gt': 'no GT model', 'pci_exp_rxn': 'the link is inside the core',
    'pci_exp_rxp': 'the link is inside the core', 'soft_reset_n': 'the model has no soft reset',
}
SV_OUTPUTS = {'axi_aclk': 'free-running at axisten_freq'}


def decl(d, wd):
    return f'{d} wire' + (f' [{wd - 1}:0]' if wd > 1 else '')


def generate(cfg_path, out_path, table=TABLE):
    c = load(cfg_path)
    cf, errs = config(c)
    if errs:
        for e in errs:
            print(f'gen_shell: {cfg_path}: {e}', file=sys.stderr)
        raise SystemExit(2)
    variants, order, rows = port_table(table)
    ports = ports_for(cf, variants, order, rows)
    name, p = cf['name'], cf['p']
    core_in, core_out, tied, unread, svo = [], [], [], [], []
    for n, d, wd in ports:
        if d == 'output':
            if n in SV_OUTPUTS:
                svo.append((n, wd))
            elif n in TIED:
                tied.append((n, wd))
            else:
                core_out.append((n, wd))
        else:
            (unread if n in UNREAD else core_in).append((n, wd))
    L = [f'// {name}: qdma (QDMA Subsystem for PCI Express, PG302)-shaped shell for Carcilator. GENERATED by tools/qdma/gen_shell.py',
         f'// from {os.path.basename(cfg_path)}; do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '//',
         f'// Configuration: {cf["bits"]}-bit, {"AXI-MM" if cf["mm"] else ""}{" + " if cf["mm"] and cf["st"] else ""}{"AXI-Stream with completion" if cf["st"] else ""}, '
         f'{cf["queues"]} queues, x{cf["lw"]} gen{cf["gen"]}, axi_aclk {cf["freq"]:g} MHz, SR-IOV {"on" if cf["sriov"] else "off"}, '
         f'descriptor bypass {"on" if cf["byp"] else "off"}.',
         '// BARs: BAR0 DMA registers (64-bit, 256 KB, MSI-X table at 0x30000), BAR2 AXI4-Lite master (4 KB).',
         '// Behind the ports: crates/qdma-carc (QdmaCore, a Carcilator foreign module): the queue engines on the endpoint pass-through core',
         '// (crates/pcie4-carc), linked to a root-complex engine running the host program chosen with +PCIE4_HOST=<name>.',
         '//', '// Outputs tied to 0:']
    for n, _ in tied:
        L.append(f'//   {n:<30} {TIED[n]}')
    L.append('// Inputs not read:')
    for n, _ in unread:
        L.append(f'//   {n:<30} {UNREAD[n]}')
    L += ['', '`timescale 1ps/1ps', '']
    core_ports = [('input', 'axi_aclk', 1)] + [('input', n, wd) for n, wd in core_in] + [('output', n, wd) for n, wd in core_out]
    L.append('(* carc_foreign = "qdma_carc::QdmaCore", carc_clock = "axi_aclk" *)')
    L.append(f'module {name}_core')
    L.append('#(')
    pl = list(p.items())
    for k, (pn, pv) in enumerate(pl):
        L.append(f'  parameter longint {pn} = {pv}' + (',' if k + 1 < len(pl) else ''))
    L += [')', '(']
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'  {decl(d, wd)} {n}' + (',' if k + 1 < len(core_ports) else ''))
    L += [');', 'endmodule', '', f'module {name} (']
    for k, (n, d, wd) in enumerate(ports):
        L.append(f'  {decl(d, wd)} {n}' + (',' if k + 1 < len(ports) else ''))
    L += [');', '', f'  // axi_aclk: free-running at {cf["freq"]:g} MHz', "  reg axi_aclk_r = 1'b0;", f'  always #{cf["half"]} axi_aclk_r = ~axi_aclk_r;',
          '  assign axi_aclk = axi_aclk_r;', '', f'  {name}_core #(']
    for k, (pn, _) in enumerate(pl):
        L.append(f'    .{pn}({p[pn]})' + (',' if k + 1 < len(pl) else ''))
    L.append('  ) core (')
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'    .{n}({n})' + (',' if k + 1 < len(core_ports) else ''))
    L += ['  );', '']
    for n, wd in tied:
        L.append(f"  assign {n} = {wd}'d0;")
    L.append('endmodule')
    open(out_path, 'w').write('\n'.join(L) + '\n')
    return name, cf


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    n, cf = generate(sys.argv[1], sys.argv[2])
    print(f'gen_shell: {sys.argv[2]}: module {n}, {cf["bits"]}-bit {"MM" if cf["mm"] else ""}{"+ST" if cf["st"] else ""}')
