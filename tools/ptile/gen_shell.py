#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the Intel P-tile Avalon-ST shell (docs/ref/intel_ptile_ports.md): a module with the IP's name and exactly the port list of the
table (tools/ptile/ports.py) for the configured mode, containing coreclkout_hip generation, the PERST/ninit_done reset conversion,
the tie-offs listed in the header and the `ptile_carc::PtileCore` foreign instance (crate ptile-carc).

Usage: gen_shell.py <config.json> <out.sv>
Config (flat JSON): Component_Name, ptile_mode (x16 | x8), coreclkout_mhz, link_gen (1..4), PF0_VENDOR_ID, PF0_DEVICE_ID, PF0_SUBSYSTEM_*,
PF0_CLASS_CODE, pf0_bar<i>_size (bytes) / pf0_bar<i>_flags, msi / msix / interrupt-pin fields as the samples show.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import ports as P  # noqa: E402

CORE_IN = ['p0_rx_st_ready_i', 'p0_tx_st_data_i', 'p0_tx_st_hdr_i', 'p0_tx_st_tlp_prfx_i', 'p0_tx_st_sop_i', 'p0_tx_st_eop_i',
           'p0_tx_st_valid_i', 'p0_tx_st_err_i', 'p0_app_int_i', 'p0_flr_completed_pf_i', 'p0_app_err_valid_i', 'p0_app_err_info_i',
           'p0_flr_completed_vf_i', 'p0_flr_completed_pf_num_i', 'p0_flr_completed_vf_num_i']
CORE_OUT = ['p0_rx_st_data_o', 'p0_rx_st_hdr_o', 'p0_rx_st_tlp_prfx_o', 'p0_rx_st_sop_o', 'p0_rx_st_eop_o', 'p0_rx_st_valid_o',
            'p0_rx_st_empty_o', 'p0_rx_st_bar_range_o', 'p0_rx_st_func_num_o', 'p0_rx_st_vf_active_o', 'p0_rx_st_vf_num_o',
            'p0_tx_st_ready_o', 'p0_tx_cdts_limit_o', 'p0_tx_cdts_limit_tdm_idx_o', 'p0_link_up_o', 'p0_dl_up_o', 'p0_ltssm_state_o',
            'p0_reset_status_n', 'p0_tl_cfg_ctl_o', 'p0_tl_cfg_add_o', 'p0_tl_cfg_func_o', 'p0_dl_timer_update_o', 'p0_pm_state_o',
            'p0_pm_dstate_o', 'p0_flr_rcvd_pf_o', 'p0_10bits_tag_req_en_o', 'p0_flr_rcvd_vf_o', 'p0_flr_rcvd_pf_num_o', 'p0_flr_rcvd_vf_num_o']
SV_OUT = {'coreclkout_hip': 'free-running at coreclkout_mhz', 'p0_pin_perst_n': 'the pin_perst_n input, passed through'}
TIED = {
    'tx_p_out': 'the link is inside the core (two engines exchanging lanes in Rust)', 'tx_n_out': 'the link is inside the core',
    'p0_surprise_down_err_o': 'surprise down is not modelled',
    'p0_serr_out_o': 'error signalling is not modelled', 'p0_hip_enter_err_mode_o': 'no internal RAM errors',
    'p0_cpl_timeout_o': 'completion timeouts are not modelled', 'p0_cpl_timeout_avmm_readdata_o': 'completion timeout FIFO not modelled',
    'p0_cpl_timeout_avmm_readdata_valid_o': '-', 'p0_cpl_timeout_avmm_waitrequest_o': '-',
    
    'p0_hip_reconfig_readdata_o': 'the Hard IP reconfiguration interface is not modelled (reads return 0)',
    'p0_hip_reconfig_readdatavalid_o': '-', 'p0_hip_reconfig_waitrequest_o': '-',
}
UNREAD = {
    'refclk': 'no PHY', 'rx_p_in': 'the link is inside the core', 'rx_n_in': 'the link is inside the core',
    'p0_rx_buffer_limit_i': 'RX flow control interface: the application RX buffer is taken as unlimited (disabled by default, guide 4.4.4)',
    'p0_rx_buffer_limit_tdm_idx_i': '-', 'p0_msi_pnd_func_i': 'MSI pending bits not modelled', 'p0_msi_pnd_addr_i': '-', 'p0_msi_pnd_byte_i': '-',
    'p0_app_err_hdr_i': 'AER logging not modelled', 'p0_app_err_func_num_i': '-',
    'p0_cpl_timeout_avmm_clk_i': 'completion timeout FIFO not modelled', 'p0_cpl_timeout_avmm_read_i': '-', 'p0_cpl_timeout_avmm_write_i': '-',
    'p0_cpl_timeout_avmm_writedata_i': '-', 'p0_cpl_timeout_avmm_addr_i': '-',
    'p0_apps_pm_xmt_pme_i': 'power management events not modelled', 'p0_app_ready_entr_l23_i': '-', 'p0_app_req_retry_en_i': 'CRS not modelled',
    'p0_sys_aux_pwr_det_i': '-', 'p0_app_xfer_pending_i': '-',

    'p0_hip_reconfig_clk': 'Hard IP reconfiguration not modelled', 'p0_hip_reconfig_address_i': '-', 'p0_hip_reconfig_read_i': '-',
    'p0_hip_reconfig_write_i': '-', 'p0_hip_reconfig_writedata_i': '-',
}
SV_IN = {'pin_perst_n': 'PERST# (active low); with ninit_done low it releases the engines', 'ninit_done': 'active low "FPGA not configured"'}


def truthy(v):
    return str(v).lower() in ('1', 'true', 'yes')


def num(v, d=0):
    if v is None:
        return d
    s = str(v).strip().lower()
    return int(s, 16) if s.startswith('0x') else int(s)


def params(c):
    mode = c.get('ptile_mode', 'x16')
    if mode not in P.MODES:
        raise SystemExit(f'gen_shell: ptile_mode {mode}: want x16 or x8')
    lw = 16 if mode == 'x16' else int(c.get('link_width', 8))
    gen = int(c.get('link_gen', 4))
    if gen not in (1, 2, 3, 4):
        raise SystemExit(f'gen_shell: link_gen {gen}: the P-tile runs Gen1..Gen4')
    mhz = float(c.get('coreclkout_mhz', 400))
    half = 1e6 / (2 * mhz)
    if abs(half - round(half)) > 1e-9:
        raise SystemExit(f'gen_shell: coreclkout_mhz {mhz}: half period {half} ps is not a whole number of ps')
    p = {
        'X16': 1 if mode == 'x16' else 0, 'AXI_WIDTH': 512 if mode == 'x16' else 256, 'CQ_ALIGN_ADDR': 0, 'RQ_ALIGN_ADDR': 0, 'STRADDLE': 0,
        'LINK_WIDTH': lw, 'LINK_GEN': gen, 'USER_CLK_KHZ': int(round(mhz * 1000)), 'CLIENT_TAG': 1,
        'VENDOR_ID': num(c.get('PF0_VENDOR_ID'), 0x1172), 'DEVICE_ID': num(c.get('PF0_DEVICE_ID'), 0xe001),
        'SUBSYS_VENDOR_ID': num(c.get('PF0_SUBSYSTEM_VENDOR_ID'), 0x1172), 'SUBSYS_ID': num(c.get('PF0_SUBSYSTEM_ID'), 0x0001),
        'CLASS_CODE': num(c.get('PF0_CLASS_CODE'), 0x058000), 'REVISION_ID': num(c.get('PF0_REVISION_ID'), 0),
        'MSI_ENABLE': 1 if truthy(c.get('msi_enabled', 'true')) else 0, 'MSI_MMC': num(c.get('msi_mmc_log2'), 0),
        'MSIX_ENABLE': 1 if truthy(c.get('msix_enabled', 'false')) else 0, 'MSIX_TABLE_SIZE': num(c.get('msix_table_size'), 1),
        'MSIX_TABLE_BIR': num(c.get('msix_table_bir'), 0), 'MSIX_TABLE_OFFSET': num(c.get('msix_table_offset'), 0),
        'MSIX_PBA_BIR': num(c.get('msix_pba_bir'), 0), 'MSIX_PBA_OFFSET': num(c.get('msix_pba_offset'), 0),
        'INTX_PIN': {'INTA': 1, 'INTB': 2, 'INTC': 3, 'INTD': 4}.get(str(c.get('interrupt_pin', 'NONE')).upper(), 0),
        'DSN_ENABLE': 1 if truthy(c.get('dsn_enabled', 'false')) else 0,
        # guide 5.2.3.10 Tbl 99: the serial number is a static parameter pair (DW1 = lower 32 bits, DW2 = upper); the runtime-update port is not modelled
        'DSN_DW1': num(c.get('dsn_dw1'), 0), 'DSN_DW2': num(c.get('dsn_dw2'), 0),
        'MAX_PAYLOAD_CAP': {128: 0, 256: 1, 512: 2, 1024: 3}.get(num(c.get('max_payload_bytes'), 512), 2),
        'EXT_TAG': 1, 'FLR_TIMEOUT': num(c.get('FLR_TIMEOUT'), 100000),
    }
    for i in range(6):
        p[f'BAR{i}_SIZE'] = num(c.get(f'pf0_bar{i}_size'), 65536 if i == 0 else 0)
        p[f'BAR{i}_FLAGS'] = num(c.get(f'pf0_bar{i}_flags'), 0)
    # SR-IOV / several PFs (guide 3.2.1): pf_count PFs (the core models up to 4), vf_count_pf<n> VFs of PF n (VF numbers follow the PFs in the
    # order of Tbl 15), the VFs' device ID, BARs and MSI-X capability
    pfs = num(c.get('pf_count'), 1)
    vfs = [num(c.get(f'vf_count_pf{k}'), 0) for k in range(4)]
    if not 1 <= pfs <= 4:
        raise SystemExit(f'gen_shell: pf_count {pfs}: the shell models 1..4 physical functions')
    if any(vfs[pfs:]):
        raise SystemExit('gen_shell: vf_count_pf<n> of a PF that does not exist')
    if sum(vfs) > 64 - 4:
        raise SystemExit(f'gen_shell: {sum(vfs)} VFs: the core models at most 60 virtual functions')
    if pfs > 1 or sum(vfs):
        p['FUNCS'] = pfs
        for k in range(4):
            p[f'VF_COUNT_{k}'] = vfs[k]
        p['VF_DEVICE_ID'] = num(c.get('vf_device_id'), 0xe0f0)
        for i in range(6):
            p[f'VF_BAR{i}_SIZE'] = num(c.get(f'vf_bar{i}_size'), 65536 if i == 0 and sum(vfs) else 0)
            p[f'VF_BAR{i}_FLAGS'] = num(c.get(f'vf_bar{i}_flags'), 0)
        p['VF_MSIX_TABLE_SIZE'] = num(c.get('vf_msix_table_size'), 16)
        p['VF_MSIX_TABLE_OFFSET'] = num(c.get('vf_msix_table_offset'), 0xE000)
        p['VF_MSIX_PBA_OFFSET'] = num(c.get('vf_msix_pba_offset'), 0xF800)
    return c.get('Component_Name', 'ptile_pcie_0'), mode, int(round(half)), mhz, p


def is_sriov(p):
    return sum(p.get(f'VF_COUNT_{k}', 0) for k in range(4)) > 0


def decl(d, wd):
    return f'{d} wire' + (f' [{wd - 1}:0]' if wd > 1 else '')


def generate(cfg_path, out_path):
    c = json.load(open(cfg_path))
    name, mode, half, mhz, p = params(c)
    if not re.fullmatch(r'[A-Za-z_]\w*', name):
        raise SystemExit(f'gen_shell: Component_Name {name!r} is not a module name')
    sriov = is_sriov(p)
    rows = [(n, d, w) for n, d, w, _ in P.ports(mode, sriov)]
    tied, unread = dict(TIED), dict(UNREAD)
    for r in P.R:
        if r["flag"] == "sr" and sriov:
            (tied if r["dir"] == "output" else unread)[r["name"]] = "VF error flag interface: not modelled"
    width = {n: w for n, _, w in rows}
    dirs = {n: d for n, d, _ in rows}
    for n, d, _ in rows:
        sets = [n in CORE_OUT, n in SV_OUT, n in tied] if d == 'output' else [n in CORE_IN, n in unread, n in SV_IN]
        if sum(sets) != 1:
            raise SystemExit(f'gen_shell: port {n} ({d}) is {"unaccounted for" if sum(sets) == 0 else "claimed twice"}')
    for n in CORE_OUT + CORE_IN + list(tied) + list(unread) + list(SV_OUT) + list(SV_IN):
        if n not in dirs:
            raise SystemExit(f'gen_shell: {n} is not a port of the table')
    L = [f'// {name}: Intel P-tile Avalon-ST IP for PCI Express shell for Carcilator. GENERATED by tools/ptile/gen_shell.py from {os.path.basename(cfg_path)};',
         '// do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.', '//',
         f'// Configuration: {mode} ({"two 256-bit segments, 512-bit data" if mode == "x16" else "one 256-bit segment"}), Gen{p["LINK_GEN"]} x{p["LINK_WIDTH"]}, '
         f'coreclkout_hip {mhz:g} MHz. Ports: docs/ref/intel_ptile_ports.md (Intel/Altera 683059 v26.1.1).',
         '// Behind the ports: crates/ptile-carc (PtileCore, a Carcilator foreign module) on the pcie4 transaction core: the endpoint engine linked to',
         '// a root-complex engine running the host program chosen with +PCIE4_HOST=<name>; +PTILE_CHECK runs the Avalon-ST protocol checker.',
         '//', '// Outputs tied to 0:']
    for n in [r[0] for r in rows if r[0] in tied]:
        L.append(f'//   {n:<40} {tied[n]}')
    L.append('// Inputs not read:')
    for n in [r[0] for r in rows if r[0] in unread]:
        L.append(f'//   {n:<46} {unread[n]}')
    L += ['', '`timescale 1ps/1ps', '']
    core_ports = [('input', 'coreclkout_hip', 1), ('input', 'sys_reset_n', 1)] + [('input', n, width[n]) for n in CORE_IN] + [('output', n, width[n]) for n in CORE_OUT]
    L.append('(* carc_foreign = "ptile_carc::PtileCore", carc_clock = "coreclkout_hip" *)')
    L.append(f'module {name}_core')
    L.append('#(')
    pl = list(p.items())
    for k, (pn, pv) in enumerate(pl):
        L.append(f'  parameter longint {pn} = {pv}' + (',' if k + 1 < len(pl) else ''))
    L.append(')')
    L.append('(')
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'  {decl(d, wd)} {n}' + (',' if k + 1 < len(core_ports) else ''))
    L += [');', 'endmodule', '', f'module {name} (']
    for k, (n, d, _) in enumerate(rows):
        L.append(f'  {decl(d, width[n])} {n}' + (',' if k + 1 < len(rows) else ''))
    L += [');', '', f'  // coreclkout_hip: free-running at {mhz:g} MHz', '  reg clk_r = 1\'b0;', f'  always #{half} clk_r = ~clk_r;',
          '  assign coreclkout_hip = clk_r;', '  assign p0_pin_perst_n = pin_perst_n;',
          '  // the engines run once PERST# is released and the device is configured', '  wire sys_reset_n = (pin_perst_n === 1\'b1) && (ninit_done === 1\'b0);', '',
          f'  {name}_core #(']
    for k, (pn, _) in enumerate(pl):
        L.append(f'    .{pn}({p[pn]})' + (',' if k + 1 < len(pl) else ''))
    L.append('  ) core (')
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'    .{n}({"coreclkout_hip" if n == "coreclkout_hip" else n})' + (',' if k + 1 < len(core_ports) else ''))
    L += ['  );', '']
    for n in [r[0] for r in rows if r[0] in tied]:
        L.append(f'  assign {n} = {width[n]}\'d0;')
    L.append('endmodule')
    open(out_path, 'w').write('\n'.join(L) + '\n')
    return name, mode


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    n, m = generate(sys.argv[1], sys.argv[2])
    print(f'gen_shell: {sys.argv[2]}: module {n}, {m}')
