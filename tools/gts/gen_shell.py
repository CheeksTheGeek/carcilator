#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the Intel GTS AXI Streaming IP shell (docs/ref/intel_gts_ports.md): a module with the IP's name and exactly the port list of the table (tools/gts/ports.py) for the
configured mode, containing the coreclkout_hip_toapp generation, the PERST / ninit_done reset conversion, the tie-offs listed in the header and the `gts_carc::GtsCore` foreign
instance (crate gts-carc).

Usage: gen_shell.py <config.json> <out.sv>
Config (flat JSON): Component_Name, gts_mode (g4x8 | g4x4 | g3x8 | g3x4), coreclkout_mhz, PF0_VENDOR_ID, PF0_DEVICE_ID, PF0_SUBSYSTEM_*, PF0_CLASS_CODE, pf0_bar<i>_size (bytes) /
pf0_bar<i>_flags, msi_enabled / msix_* / interrupt_pin / max_payload_bytes / dsn_* as the samples show.
"""
import importlib.util
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location('gts_ports', os.path.join(HERE, 'ports.py'))
P = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(P)

CORE_IN = ['p0_pin_perst_n_i', 'ninit_done', 'p0_subsystem_cold_rst_n', 'p0_subsystem_warm_rst_n', 'p0_i_ss_vccl_syspll_locked', 'p0_app_ss_st_rx_tready', 'p0_app_ss_st_tx_tvalid',
           'p0_app_ss_st_tx_tdata', 'p0_app_ss_st_tx_tkeep', 'p0_app_ss_st_tx_tlast', 'p0_app_ss_st_flrcmpl_tvalid', 'p0_app_ss_st_flrcmpl_tdata', 'p0_app_ss_lite_csr_awvalid',
           'p0_app_ss_lite_csr_awaddr', 'p0_app_ss_lite_csr_wvalid', 'p0_app_ss_lite_csr_wdata', 'p0_app_ss_lite_csr_wstrb', 'p0_app_ss_lite_csr_bready', 'p0_app_ss_lite_csr_arvalid',
           'p0_app_ss_lite_csr_araddr', 'p0_app_ss_lite_csr_rready']
CORE_OUT = ['p0_ss_app_st_rx_tvalid', 'p0_ss_app_st_rx_tdata', 'p0_ss_app_st_rx_tkeep', 'p0_ss_app_st_rx_tlast', 'p0_ss_app_st_tx_tready', 'p0_ss_app_st_txcrdt_tvalid',
            'p0_ss_app_st_txcrdt_tdata', 'p0_ss_app_st_flrrcvd_tvalid', 'p0_ss_app_st_flrrcvd_tdata', 'p0_ss_app_st_flrcmpl_tready', 'p0_ss_app_lite_csr_awready',
            'p0_ss_app_lite_csr_wready', 'p0_ss_app_lite_csr_bvalid', 'p0_ss_app_lite_csr_bresp', 'p0_ss_app_lite_csr_arready', 'p0_ss_app_lite_csr_rvalid',
            'p0_ss_app_lite_csr_rdata', 'p0_ss_app_lite_csr_rresp', 'p0_ss_app_linkup', 'p0_ss_app_dlup', 'p0_ss_app_ltssmstate', 'p0_reset_status_n', 'p0_subsystem_cold_rst_ack_n',
            'p0_subsystem_warm_rst_ack_n', 'p0_subsystem_rst_rdy']
SV_OUT = {'p0_coreclkout_hip_toapp': 'free-running at coreclkout_mhz', 'p0_pin_perst_n': 'the p0_pin_perst_n_i input, passed through'}
TIED = {
    'tx_p_out': 'the link is inside the core (two engines exchanging lanes in Rust)', 'tx_n_out': 'the link is inside the core',
    'p0_ss_app_serr': 'error signalling is not modelled', 'p0_ss_app_int_status': 'legacy interrupts are a Root Port output (Endpoint only)',
    'p0_ss_app_surprise_down_err': 'surprise down is not modelled', 'p0_initiate_warmrst_req': 'the IP never asks for a warm reset',
}
UNREAD = {
    'refclk0': 'no PHY', 'refclk1': 'no PHY', 'p0_i_syspll_c0_clk': 'no PHY', 'p0_axi_lite_clk': 'the AXI4-Lite and FLR interfaces are sampled on p0_axi_st_clk (one clock)',
    'i_flux_clk': 'no PHY', 'rx_p_in': 'the link is inside the core', 'rx_n_in': 'the link is inside the core',
    'p0_axi_st_areset_n': 'the datapath follows the IP\'s own reset (p0_reset_status_n)', 'p0_axi_lite_areset_n': '-', 'p0_subsystem_rst_req': 'the reset entry handshake is reduced to the acknowledgements',
    'p0_initiate_rst_req_rdy': '-', 'p0_app_ss_st_rx_tuser_halt': 'halting a TLP type is not modelled',
}


def truthy(v):
    return str(v).lower() in ('1', 'true', 'yes')


def num(v, d=0):
    if v is None:
        return d
    s = str(v).strip().lower()
    return int(s, 16) if s.startswith('0x') else int(s)


def params(c):
    mode = c.get('gts_mode', 'g4x8')
    if mode not in P.MODES:
        raise SystemExit(f'gen_shell: gts_mode {mode}: want one of {" ".join(P.MODES)}')
    a, b, gen = P.MODE[mode]
    mhz = float(c.get('coreclkout_mhz', 400))
    half = 1e6 / (2 * mhz)
    if abs(half - round(half)) > 1e-9:
        raise SystemExit(f'gen_shell: coreclkout_mhz {mhz}: half period {half} ps is not a whole number of ps')
    if truthy(c.get('gts_sideband_header', 'false')):
        raise SystemExit('gen_shell: gts_sideband_header: the shell core runs the inline header (the sideband header ports are in tools/gts/ports.py only)')
    p = {
        'X16': 1 if a == 512 else 0, 'X4': 1 if a == 128 else 0, 'AXI_WIDTH': a, 'CQ_ALIGN_ADDR': 0, 'RQ_ALIGN_ADDR': 0, 'STRADDLE': 0, 'LINK_WIDTH': b, 'LINK_GEN': gen,
        'USER_CLK_KHZ': int(round(mhz * 1000)), 'CLIENT_TAG': 1,
        'VENDOR_ID': num(c.get('PF0_VENDOR_ID'), 0x1172), 'DEVICE_ID': num(c.get('PF0_DEVICE_ID'), 0xe001), 'SUBSYS_VENDOR_ID': num(c.get('PF0_SUBSYSTEM_VENDOR_ID'), 0x1172),
        'SUBSYS_ID': num(c.get('PF0_SUBSYSTEM_ID'), 0x0001), 'CLASS_CODE': num(c.get('PF0_CLASS_CODE'), 0x058000), 'REVISION_ID': num(c.get('PF0_REVISION_ID'), 0),
        'MSI_ENABLE': 1 if truthy(c.get('msi_enabled', 'true')) else 0, 'MSI_MMC': num(c.get('msi_mmc_log2'), 0),
        'MSIX_ENABLE': 1 if truthy(c.get('msix_enabled', 'false')) else 0, 'MSIX_TABLE_SIZE': num(c.get('msix_table_size'), 1), 'MSIX_TABLE_BIR': num(c.get('msix_table_bir'), 0),
        'MSIX_TABLE_OFFSET': num(c.get('msix_table_offset'), 0), 'MSIX_PBA_BIR': num(c.get('msix_pba_bir'), 0), 'MSIX_PBA_OFFSET': num(c.get('msix_pba_offset'), 0),
        'INTX_PIN': 0, 'DSN_ENABLE': 1 if truthy(c.get('dsn_enabled', 'false')) else 0, 'DSN_DW1': num(c.get('dsn_dw1'), 0), 'DSN_DW2': num(c.get('dsn_dw2'), 0),
        'MAX_PAYLOAD_CAP': {128: 0, 256: 1, 512: 2, 1024: 3}.get(num(c.get('max_payload_bytes'), 512), 2), 'EXT_TAG': 1, 'FLR_TIMEOUT': num(c.get('FLR_TIMEOUT'), 100000),
    }
    for i in range(6):
        p[f'BAR{i}_SIZE'] = num(c.get(f'pf0_bar{i}_size'), 65536 if i == 0 else 0)
        p[f'BAR{i}_FLAGS'] = num(c.get(f'pf0_bar{i}_flags'), 0)
    p['CTRL_SHADOW'] = 1 if truthy(c.get('gts_control_shadow', 'false')) else 0
    return c.get('Component_Name', 'gts_pcie_0'), mode, int(round(half)), mhz, p


def decl(d, wd):
    return f'{d} wire' + (f' [{wd - 1}:0]' if wd > 1 else '')


def generate(cfg_path, out_path):
    c = json.load(open(cfg_path))
    name, mode, half, mhz, p = params(c)
    if not re.fullmatch(r'[A-Za-z_]\w*', name):
        raise SystemExit(f'gen_shell: Component_Name {name!r} is not a module name')
    shadow = truthy(c.get('gts_control_shadow', 'false'))
    rows = [(n, d, w) for n, d, w, _ in P.ports(mode, False, shadow)]
    core_out_all = CORE_OUT + (['p0_ss_app_st_ctrlshadow_tvalid', 'p0_ss_app_st_ctrlshadow_tdata'] if shadow else [])
    dirs = {n: d for n, d, _ in rows}
    width = {n: w for n, _, w in rows}
    for n, d, _ in rows:
        sets = [n in core_out_all, n in SV_OUT, n in TIED] if d == 'output' else [n in CORE_IN, n in UNREAD, n == 'p0_axi_st_clk']   # (p0_axi_st_clk: the core's clock)
        if sum(sets) != 1:
            raise SystemExit(f'gen_shell: port {n} ({d}) is {"unaccounted for" if sum(sets) == 0 else "claimed twice"}')
    for n in CORE_IN + core_out_all + list(TIED) + list(UNREAD) + list(SV_OUT):
        if n not in dirs:
            raise SystemExit(f'gen_shell: {n} is not a port of the table')
    a, b, gen = P.MODE[mode]
    L = [f'// {name}: Intel GTS AXI Streaming IP for PCI Express shell for Carcilator. GENERATED by tools/gts/gen_shell.py from {os.path.basename(cfg_path)};',
         '// do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.', '//',
         f'// Configuration: {mode} (PCIe {gen}.0 x{b}, AXI4-Stream {a} bit, inline header), p0_coreclkout_hip_toapp {mhz:g} MHz. Ports: docs/ref/intel_gts_ports.md (Intel/Altera 813754, 2026.08.14).',
         '// Behind the ports: crates/gts-carc (GtsCore, a Carcilator foreign module) on the pcie4 transaction core: the endpoint engine linked to a root-complex engine running the host',
         '// program chosen with +PCIE4_HOST=<name>; +GTS_CHECK runs the protocol checker.', '//', '// Outputs tied to 0:']
    for n in [r[0] for r in rows if r[0] in TIED]:
        L.append(f'//   {n:<40} {TIED[n]}')
    L.append('// Inputs not read:')
    for n in [r[0] for r in rows if r[0] in UNREAD]:
        L.append(f'//   {n:<46} {UNREAD[n]}')
    L += ['', '`timescale 1ps/1ps', '']
    core_ports = ([('input', 'p0_axi_st_clk', 1), ('input', 'sys_reset_n', 1)] + [('input', n, width[n]) for n in CORE_IN] + [('output', n, width[n]) for n in core_out_all])
    cname = f'{name}_core'
    L.append('(* carc_foreign = "gts_carc::GtsCore", carc_clock = "p0_axi_st_clk" *)')
    L.append(f'module {cname}')
    L.append('#(')
    pl = list(p.items())
    for i, (pn, pv) in enumerate(pl):
        L.append(f'  parameter longint {pn} = {pv}' + (',' if i + 1 < len(pl) else ''))
    L.append(')')
    L.append('(')
    for i, (d, n, wd) in enumerate(core_ports):
        L.append(f'  {decl(d, wd)} {n}' + (',' if i + 1 < len(core_ports) else ''))
    L += [');', 'endmodule', '', f'module {name} (']
    for k, (n, d, _) in enumerate(rows):
        L.append(f'  {decl(d, width[n])} {n}' + (',' if k + 1 < len(rows) else ''))
    L += [');', '', f'  // p0_coreclkout_hip_toapp: free-running at {mhz:g} MHz (the application drives p0_axi_st_clk and p0_axi_lite_clk from it)', "  reg clk_r = 1'b0;", f'  always #{half} clk_r = ~clk_r;',
          '  assign p0_coreclkout_hip_toapp = clk_r;', '  assign p0_pin_perst_n = p0_pin_perst_n_i;',
          '  // the engines run once PERST# is released and the device is configured',
          "  wire sys_reset_n = (p0_pin_perst_n_i === 1'b1) && (ninit_done === 1'b0);", '', f'  {cname} #(']
    for i, (pn, pv) in enumerate(pl):
        L.append(f'    .{pn}({pv})' + (',' if i + 1 < len(pl) else ''))
    L.append('  ) core (')
    for i, (d, n, wd) in enumerate(core_ports):
        L.append(f'    .{n}({n})' + (',' if i + 1 < len(core_ports) else ''))
    L += ['  );', '']
    for n in [r[0] for r in rows if r[0] in TIED]:
        L.append(f"  assign {n} = {width[n]}'d0;")
    L.append('endmodule')
    open(out_path, 'w').write('\n'.join(L) + '\n')
    return name, mode


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    n, m = generate(sys.argv[1], sys.argv[2])
    print(f'gen_shell: {sys.argv[2]}: module {n}, {m}')
