#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the xdma-shaped DMA/Bridge shell (docs/design/xdma-shell.md).

Usage: gen_shell.py <ip.xci | config.json> <out.sv>

The input is the user's Vivado .xci (JSON: ip_inst.parameters.component_parameters) or a flat JSON object with the same parameter
names (tools/xdma/samples/*.json). The output module has the user's IP module name (Component_Name) and EXACTLY the port list of
docs/ref/xdma_ports.md for the configuration: the AXI width, interface (AXI4 memory mapped or AXI4-Stream), the AXI4-Lite master /
slave and bypass groups, the MSI-X port, one stream pair per DMA channel, `usr_irq_req/ack` as wide as the configured user
interrupts and the serial lanes as wide as the link. Inside: axi_aclk generation at axisten_freq and one
`xdma_carc::XdmaCore` foreign module (crate xdma-carc) with the configuration as parameters.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TABLE = os.path.join(HERE, '..', '..', 'docs', 'ref', 'xdma_ports.md')

# parameters of the foreign module that are the pcie4 core's (pcie4_carc::cfg::param)
SCALE = {'Bytes': 1, 'Kilobytes': 1 << 10, 'Megabytes': 1 << 20, 'Gigabytes': 1 << 30}


def port_table(path=TABLE):
    """({variant: {port: (dir, width)}}, order) from the generated table."""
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
        raise SystemExit(f'gen_shell: {path}: no port rows (run tools/xdma/ports.sh)')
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
    name = c.get('component_name') or 'xdma_0'
    if not re.fullmatch(r'[A-Za-z_]\w*', str(name)):
        errs.append(f'Component_Name {name!r} is not a module name')
    bridge = str(c.get('functional_mode', 'DMA')) == 'AXI_Bridge'
    if str(c.get('functional_mode', 'DMA')) not in ('DMA', 'AXI_Bridge'):
        errs.append(f'functional_mode {c.get("functional_mode")}: only DMA and AXI_Bridge are modelled')
    bits = int(str(c.get('axi_data_width', '64_bit')).split('_')[0])
    if bits not in (64, 128, 256, 512):
        errs.append(f'axi_data_width {bits}')
    st = str(c.get('xdma_axi_intf_mm', 'AXI_Memory_Mapped')) == 'AXI_Stream'
    lw = int(str(c.get('pl_link_cap_max_link_width', 'X1')).lstrip('Xx'))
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
    h2c, c2h = int(c.get('xdma_rnum_chnl', 1)), int(c.get('xdma_wnum_chnl', 1))
    nirq = int(c.get('xdma_num_usr_irq', 1))
    if bridge:
        h2c = c2h = 0
        nirq = 1  # the bridge variant has a single usr_irq_req / usr_irq_ack bit (docs/ref/xdma_ports.md)
        st = False
    lite, slave, byp = truthy(c.get('axilite_master_en', False)), truthy(c.get('xdma_axilite_slave', False)), truthy(c.get('axist_bypass_en', False))
    msix = truthy(c.get('pf0_msix_enabled', False))
    cfg_mgmt = truthy(c.get('cfg_mgmt_if', True))  # PG195 "Enable cfg_mgmt interface": without it the cfg_mgmt_* ports do not exist
    # descriptor bypass: Vivado dsc_bypass_rd (H2C channels) / dsc_bypass_wr (C2H), a 4-digit binary mask, LSB = channel 0
    dsc_rd, dsc_wr = (int(str(c.get(k, '0000')), 2) for k in ('dsc_bypass_rd', 'dsc_bypass_wr'))
    if dsc_rd >> h2c or dsc_wr >> c2h:
        errs.append(f'dsc_bypass_rd {dsc_rd:#x} / dsc_bypass_wr {dsc_wr:#x} name a channel beyond {h2c} H2C / {c2h} C2H')
    sz = lambda a, b, d: int(c.get(a, d[0])) * SCALE[str(c.get(b, d[1]))]
    # BAR layout as the Linux driver expects (libxdma identify_bars): [AXI-Lite master] [DMA registers] [bypass]
    bars = []
    bridge_bars = {}
    if bridge:
        # AXI Bridge: PCIe BAR n is `pf0_barN_*` (enabled / size / scale / 64-bit / prefetchable), translated to AXI by pciebar2axibar_n
        for i in range(6):
            if truthy(c.get(f'pf0_bar{i}_enabled', i == 0)):
                bridge_bars[i] = (sz(f'pf0_bar{i}_size', f'pf0_bar{i}_scale', (128, 'Kilobytes')),
                                  int(truthy(c.get(f'pf0_bar{i}_64bit', False))) | int(truthy(c.get(f'pf0_bar{i}_prefetchable', False))) << 1)
        bars = [(f'bar{i}', v[0]) for i, v in bridge_bars.items()]
    elif lite:
        bars.append(('lite', sz('axilite_master_size', 'axilite_master_scale', (1, 'Megabytes'))))
    if not bridge:
        bars.append(('dma', max(sz('xdma_size', 'xdma_scale', (64, 'Kilobytes')), 1 << 16 if msix else 1 << 15)))
    if byp and not bridge:
        bars.append(('byp', sz('axist_bypass_size', 'axist_bypass_scale', (1, 'Megabytes'))))
    idx = {r: i for i, (r, _) in enumerate(bars)}
    msix_cap = bridge and msix  # the AXI Bridge advertises the MSI-X capability (pf0_msix_cap_*, PG194 Table 11); the table is user logic
    if bridge:
        idx = {'dma': 255}
        lite = byp = msix = False
        slave = True  # s_axil_* is the bridge's control port
    mmc = str(c.get('pf0_msi_cap_multimsgcap', '1_vector')).split('_')[0]
    cls = hexv(c.get('pf0_class_code'), 0x070001)
    p = {
        'AXI_WIDTH': bits, 'CQ_ALIGN_ADDR': 0, 'RQ_ALIGN_ADDR': 0, 'STRADDLE': 0, 'LINK_WIDTH': lw, 'LINK_GEN': gen,
        'USER_CLK_KHZ': int(round(freq * 1000)), 'CLIENT_TAG': 1,
        'VENDOR_ID': hexv(c.get('vendor_id'), 0x10ee), 'DEVICE_ID': hexv(c.get('pf0_device_id'), 0x9038),
        'SUBSYS_VENDOR_ID': hexv(c.get('pf0_subsystem_vendor_id'), 0x10ee), 'SUBSYS_ID': hexv(c.get('pf0_subsystem_id'), 0x0007),
        'CLASS_CODE': cls, 'REVISION_ID': hexv(c.get('pf0_revision_id'), 0),
        'MSI_ENABLE': 1 if truthy(c.get('pf0_msi_enabled', True)) else 0,
        'MSI_MMC': int(mmc).bit_length() - 1 if mmc.isdigit() else 0,
        'MSIX_ENABLE': 1 if msix else 0,
        'INTX_PIN': {'INTA': 1, 'INTB': 2, 'INTC': 3, 'INTD': 4}.get(str(c.get('pf0_interrupt_pin', 'INTA')).upper(), 0),
        'MAX_PAYLOAD_CAP': 3, 'EXT_TAG': 1,
        'DSC_BYP_RD': dsc_rd, 'DSC_BYP_WR': dsc_wr, 'XDMA_ST': int(st), 'NUM_H2C': h2c, 'NUM_C2H': c2h, 'NUM_USR_IRQ': nirq,
        'LITE_BAR': idx.get('lite', 255), 'DMA_BAR': idx['dma'], 'BYP_BAR': idx.get('byp', 255),
    }
    for i in range(6):
        if bridge:
            p[f'BAR{i}_SIZE'], p[f'BAR{i}_FLAGS'] = bridge_bars.get(i, (0, 0))
        else:
            p[f'BAR{i}_SIZE'] = bars[i][1] if i < len(bars) else 0
            p[f'BAR{i}_FLAGS'] = 0
    if msix_cap:
        # PG194 Table 11: pf0_msix_cap_table_size is the PCI Table Size field (N - 1), the BIR / offsets say where the user logic keeps the table
        bir = lambda k: int(str(c.get(k, 'BAR_0')).replace('BAR_', '').replace('BAR', '') or 0)
        p['MSIX_ENABLE'] = 1
        p['MSIX_TABLE_SIZE'] = hexv(c.get('pf0_msix_cap_table_size'), 0) + 1
        p['MSIX_TABLE_BIR'] = bir('pf0_msix_cap_table_bir')
        p['MSIX_TABLE_OFFSET'] = hexv(c.get('pf0_msix_cap_table_offset'), 0)
        p['MSIX_PBA_BIR'] = bir('pf0_msix_cap_pba_bir')
        p['MSIX_PBA_OFFSET'] = hexv(c.get('pf0_msix_cap_pba_offset'), 0)
    if bridge:
        p['BRIDGE'] = 1
        p['AXIBAR_NUM'] = int(c.get('axibar_num', 1))
        for i in range(6):
            p[f'PCIEBAR2AXIBAR_{i}'] = hexv(c.get(f'pciebar2axibar_{i}'), 0)
            p[f'AXIBAR_{i}'] = hexv(c.get(f'axibar_{i}'), 0)
            p[f'AXIBAR_HIGH_{i}'] = hexv(c.get(f'axibar_highaddr_{i}'), 0)
            p[f'AXIBAR2PCIEBAR_{i}'] = hexv(c.get(f'axibar2pciebar_{i}'), 0)
    if not bridge and (not 0 <= h2c <= 4 or not 0 <= c2h <= 4 or h2c + c2h == 0):
        errs.append(f'{h2c} H2C / {c2h} C2H channels')
    if not 1 <= nirq <= 16:
        errs.append(f'xdma_num_usr_irq {nirq}')
    return dict(name=str(name), bits=bits, st=st, lw=lw, half=int(round(half_ps)), p=p, h2c=h2c, c2h=c2h, nirq=nirq,
                dsc_rd=dsc_rd, dsc_wr=dsc_wr, lite=lite, slave=slave, byp=byp, msix=msix, cfg_mgmt=cfg_mgmt, bridge=bridge, freq=freq, gen=gen, bars=bars), errs


def variant_for(cf, variants):
    if cf['bridge']:
        return f'bridge{cf["bits"]}' if f'bridge{cf["bits"]}' in variants else 'bridge128'
    v = f'{"st" if cf["st"] else "mm"}{cf["bits"]}'
    if v not in variants:
        raise SystemExit(f'gen_shell: no table column for {v} (have {variants})')
    return v


def ports_for(cf, variants, order, rows):
    """[(name, dir, width)] for the configuration, in table order."""
    base = variant_for(cf, variants)
    out = []
    mm_extra = 'mm128_msix' if 'mm128_msix' in variants else None

    def w(n, col):
        c = rows[n][1].get(col, '-')
        if c == '-':
            return None
        c = int(c)
        if cf['bridge'] and base == 'bridge128' and cf['bits'] != 128:
            # no Vivado column for this width: the bridge's data and strobe ports scale with axi_data_width, nothing else does
            if re.search(r'(wdata|rdata)$', n):
                return cf['bits']
            if n.endswith('wstrb') and c == 16:
                return cf['bits'] // 8
        return c

    for n in order:
        d = rows[n][0]
        wd = w(n, base)
        if n.startswith('m_axil_') and not cf['lite']:
            continue
        if n.startswith('cfg_mgmt_') and not cf['cfg_mgmt']:
            continue
        if n.startswith('s_axil_') and not cf['slave']:
            continue
        if wd is None:
            # a port the base column lacks: only the MSI-X port is wanted (the bypass group is built below from m_axi_)
            if cf['msix'] and mm_extra and w(n, mm_extra) is not None and w(n, 'mm128') is None and not n.startswith('m_axib_'):
                wd = w(n, mm_extra)
            else:
                continue
        if n.startswith('pci_exp_'):
            wd = cf['lw']
        elif n in ('usr_irq_req', 'usr_irq_ack'):
            wd = cf['nirq']
        elif re.search(r'_\d+$', n) and (n.startswith('m_axis_h2c_') or n.startswith('s_axis_c2h_') or n.startswith('h2c_sts_') or n.startswith('c2h_sts_')):
            continue  # replicated per channel below
        out.append((n, d, wd))
    # stream ports per channel (the table holds channel 0)
    chan = [n for n in order if re.search(r'_0$', n) and re.match(r'(m_axis_h2c_|s_axis_c2h_|h2c_sts_|c2h_sts_)', n) and w(n, base) is not None]
    if cf['st']:
        for n in chan:
            k = cf['h2c'] if ('h2c' in n) else cf['c2h']
            for i in range(k):
                out.append((n[:-1] + str(i), rows[n][0], w(n, base)))
    # descriptor bypass ports: the table holds channel 0 (`_0`), replicated per enabled channel
    for d, mask in (('h2c', cf['dsc_rd']), ('c2h', cf['dsc_wr'])):
        for n in order:
            if re.fullmatch(d + r'_dsc_byp_\w+_0', n):
                col = 'mm128_dscbyp'
                for i in range(4):
                    if mask >> i & 1:
                        out.append((n[:-1] + str(i), rows[n][0], w(n, col)))
    # bypass: an AXI4 master like m_axi_ with the m_axib_ prefix
    if cf['byp']:
        for n in order:
            if n.startswith('m_axi_') and w(n, base) is not None:
                out.append(('m_axib_' + n[len('m_axi_'):], rows[n][0], w(n, base)))
    return out


# ports the foreign module reads or drives: everything under these prefixes plus the named ones
CORE_PREFIX = ('s_axib_', 'h2c_dsc_byp_', 'c2h_dsc_byp_', 'm_axi_', 'm_axib_', 'm_axil_', 's_axil_', 'm_axis_h2c_', 's_axis_c2h_', 'h2c_sts_', 'c2h_sts_')
CORE_OUT_NAMED = {'cfg_mgmt_read_data', 'cfg_mgmt_read_write_done', 'cfg_ltssm_state', 'axi_ctl_aresetn', 'interrupt_out', 'user_lnk_up', 'axi_aresetn', 'usr_irq_ack', 'msi_enable', 'msix_enable', 'msi_vector_width'}
CORE_IN_NAMED = {'cfg_mgmt_addr', 'cfg_mgmt_byte_enable', 'cfg_mgmt_read', 'cfg_mgmt_write', 'cfg_mgmt_write_data', 'sys_rst_n', 'usr_irq_req'}
SV_OUTPUTS = {'axi_aclk': 'free-running at axisten_freq'}
TIED = {
    'pci_exp_txn': 'the link is inside the core (two engines exchanging lanes in Rust)',
    'pci_exp_txp': 'the link is inside the core',
}
UNREAD = {
    'sys_clk': 'axi_aclk is generated from axisten_freq', 'sys_clk_gt': 'no GT model',
    'pci_exp_rxn': 'the link is inside the core', 'pci_exp_rxp': 'the link is inside the core',
}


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
        is_core = n.startswith(CORE_PREFIX) or n in CORE_OUT_NAMED or n in CORE_IN_NAMED
        if d == 'output':
            if is_core:
                core_out.append((n, wd))
            elif n in SV_OUTPUTS:
                svo.append((n, wd))
            elif n in TIED:
                tied.append((n, wd))
            else:
                sys.exit(f'gen_shell: output port {n} is unaccounted for')
        else:
            if not is_core and n not in UNREAD:
                sys.exit(f'gen_shell: input port {n} is unaccounted for')
            (core_in if is_core else unread).append((n, wd))
    width = {n: wd for n, _, wd in ports}
    L = [f'// {name}: xdma (DMA/Bridge Subsystem for PCI Express, PG195)-shaped shell for Carcilator. GENERATED by tools/xdma/gen_shell.py',
         f'// from {os.path.basename(cfg_path)}; do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '//',
         f'// Configuration: {cf["bits"]}-bit {"AXI Bridge (AXI4 master + slave)" if cf["bridge"] else "AXI4-Stream" if cf["st"] else "AXI4 memory-mapped"}, {cf["h2c"]} H2C / {cf["c2h"]} C2H channel(s), '
         f'{cf["nirq"]} user interrupt(s), x{cf["lw"]} gen{cf["gen"]}, axi_aclk {cf["freq"]:g} MHz, '
         f'AXI4-Lite master {"on" if cf["lite"] else "off"}, slave {"on" if cf["slave"] else "off"}, bypass {"on" if cf["byp"] else "off"}, '
         f'MSI-X {"on" if cf["msix"] else "off"}, descriptor bypass H2C {cf["dsc_rd"]:#x} C2H {cf["dsc_wr"]:#x}.',
         '// BARs: ' + ', '.join(f'BAR{i} {r} {s:#x} B' for i, (r, s) in enumerate(cf['bars'])) + '.',
         '// Behind the ports: crates/xdma-carc (XdmaCore, a Carcilator foreign module): our DMA engine on the endpoint pass-through core',
         '// (crates/pcie4-carc), linked to a root-complex engine running the host program chosen with +PCIE4_HOST=<name>.',
         '//', '// Outputs tied to 0:']
    for n, _ in tied:
        L.append(f'//   {n:<30} {TIED[n]}')
    L.append('// Inputs not read:')
    for n, _ in unread:
        L.append(f'//   {n:<30} {UNREAD[n]}')
    L += ['', '`timescale 1ps/1ps', '']
    core_ports = [('input', 'axi_aclk', 1), ('input', 'sys_rst_n', 1)]
    seen = {'axi_aclk', 'sys_rst_n'}
    for n, wd in core_in:
        if n not in seen:
            core_ports.append(('input', n, wd))
            seen.add(n)
    core_ports += [('output', n, wd) for n, wd in core_out]
    L.append('(* carc_foreign = "xdma_carc::XdmaCore", carc_clock = "axi_aclk" *)')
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
    print(f'gen_shell: {sys.argv[2]}: module {n}, {cf["bits"]}-bit {"ST" if cf["st"] else "MM"}')
