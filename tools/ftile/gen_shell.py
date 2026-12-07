#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the Intel F-tile Avalon-ST shell (docs/ref/intel_ftile_ports.md): a module with the IP's name and exactly the port list of the
table (tools/ftile/ports.py) for the configured mode, containing coreclkout_hip generation, the PERST/ninit_done reset conversion,
the tie-offs listed in the header and the `ftile_carc::FtileCore` foreign instance (crate ftile-carc).

Usage: gen_shell.py <config.json> <out.sv>
Config (flat JSON): Component_Name, ftile_mode (x16 | x8), coreclkout_mhz, link_gen (1..4), PF0_VENDOR_ID, PF0_DEVICE_ID, PF0_SUBSYSTEM_*,
PF0_CLASS_CODE, pf0_bar<i>_size (bytes) / pf0_bar<i>_flags, msi / msix / interrupt-pin fields as the samples show. `ftile_port_mode`: `endpoint` or `root_port` (the guide's Port Mode
parameter, one role for every port of an IP; Configuration Mode 0 (x16) may be either, Mode 1 (2x8, x8) is Endpoint only and Mode 2 (4x4) Root Port only: Tbl 10); `tl_bypass_upstream` /
`tl_bypass_downstream` (TLP Bypass, guide 3.3, Tbl 41: x16 UP | DN, x8x8 UP/UP, UP/DN, DN/DN, x4x4x4x4 all UP or all DN; the roles are per port: `port<k>_ftile_port_mode`); `hot_plug_enabled`
(Root Port: the `sys_*` interface, guide 4.8), `parity_enabled` (the byte parity ports, 4.4).
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
import importlib.util  # noqa: E402

# the F-tile port table, loaded by path: tools/rtile/gen_shell.py loads this file next to its own `ports` module
_spec = importlib.util.spec_from_file_location('ftile_ports', os.path.join(HERE, 'ports.py'))
P = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(P)

CORE_IN = ['p0_rx_st_ready_i', 'p0_tx_st_data_i', 'p0_tx_st_hdr_i', 'p0_tx_st_tlp_prfx_i', 'p0_tx_st_sop_i', 'p0_tx_st_eop_i',
           'p0_tx_st_valid_i', 'p0_tx_st_err_i', 'p0_app_int_i', 'p0_flr_completed_pf_i', 'p0_app_err_valid_i', 'p0_app_err_info_i',
           'p0_flr_completed_vf_i', 'p0_flr_completed_pf_num_i', 'p0_flr_completed_vf_num_i']
CORE_OUT = ['p0_rx_st_data_o', 'p0_rx_st_hdr_o', 'p0_rx_st_tlp_prfx_o', 'p0_rx_st_sop_o', 'p0_rx_st_eop_o', 'p0_rx_st_valid_o',
            'p0_rx_st_empty_o', 'p0_rx_st_bar_range_o', 'p0_rx_st_func_num_o', 'p0_rx_st_vf_active_o', 'p0_rx_st_vf_num_o',
            'p0_tx_st_ready_o', 'p0_tx_cdts_limit_o', 'p0_tx_cdts_limit_tdm_idx_o', 'p0_link_up_o', 'p0_dl_up_o', 'p0_ltssm_state_o',
            'p0_reset_status_n', 'p0_tl_cfg_ctl_o', 'p0_tl_cfg_add_o', 'p0_tl_cfg_func_o', 'p0_dl_timer_update_o', 'p0_pm_state_o',
            'p0_pm_dstate_o', 'p0_flr_rcvd_pf_o', 'p0_10bits_tag_req_en_o', 'p0_flr_rcvd_vf_o', 'p0_flr_rcvd_pf_num_o', 'p0_flr_rcvd_vf_num_o']
CII_IN = ['p0_cii_override_en_i', 'p0_cii_override_din_i', 'p0_cii_halt_i']
CII_OUT = ['p0_cii_req_o', 'p0_cii_hdr_poisoned_o', 'p0_cii_hdr_first_be_o', 'p0_cii_func_num_o', 'p0_cii_wr_vf_active_o', 'p0_cii_vf_num_o',
           'p0_cii_wr_o', 'p0_cii_addr_o', 'p0_cii_dout_o']
SV_OUT = {'coreclkout_hip': 'free-running at coreclkout_mhz', 'p0_pin_perst_n': 'the pin_perst_n input, passed through'}
TIED = {
    'tx_p_out': 'the link is inside the core (two engines exchanging lanes in Rust)', 'tx_n_out': 'the link is inside the core',
    'p0_surprise_down_err_o': 'surprise down is not modelled',
    'p0_serr_out_o': 'error signalling is not modelled', 'p0_hip_enter_err_mode_o': 'no internal RAM errors',
    'p0_cpl_timeout_o': 'completion timeouts are not modelled',
    'p0_hip_reconfig_readdata': 'the Hard IP reconfiguration interface is not modelled (reads return 0)',
    'p0_hip_reconfig_readdatavalid': '-', 'p0_hip_reconfig_waitrequest': '-',
}
UNREAD = {
    'refclk0': 'no PHY', 'refclk1': 'no PHY', 'refclk2': 'no PHY', 'refclk3': 'no PHY', 'pcie_systempll_clk': 'no PHY', 'rx_p_in': 'the link is inside the core', 'rx_n_in': 'the link is inside the core',
    'p0_rx_buffer_limit_i': 'RX flow control interface: the application RX buffer is taken as unlimited (disabled by default, guide 4.4.4)',
    'p0_rx_buffer_limit_tdm_idx_i': '-', 'p0_msi_pnd_func_i': 'MSI pending bits not modelled', 'p0_msi_pnd_addr_i': '-', 'p0_msi_pnd_byte_i': '-',
    'p0_app_err_hdr_i': 'AER logging not modelled', 'p0_app_err_func_num_i': '-',
    'p0_apps_pm_xmt_pme_i': 'power management events not modelled', 'p0_app_ready_entr_l23_i': '-', 'p0_app_req_retry_en_i': 'CRS not modelled',
    'p0_sys_aux_pwr_det_i': '-', 'p0_app_xfer_pending_i': '-',

    'p0_hip_reconfig_clk': 'Hard IP reconfiguration not modelled', 'p0_hip_reconfig_address': '-', 'p0_hip_reconfig_read': '-',
    'p0_hip_reconfig_write': '-', 'p0_hip_reconfig_writedata': '-',
}
# Root Port mode (the `4x4` mode, guide Tbl 10): the EP-only ports are absent (P.EP_ONLY), the Hard IP reconfiguration interface (the Root Port's own configuration space) is
# served by the core, `int_status_o` is tied 0 (the device never raises a legacy interrupt), the RP-only inputs are not read
RP_HIP_IN = ['p0_hip_reconfig_address', 'p0_hip_reconfig_read', 'p0_hip_reconfig_write', 'p0_hip_reconfig_writedata']
RP_HIP_OUT = ['p0_hip_reconfig_readdata', 'p0_hip_reconfig_readdatavalid', 'p0_hip_reconfig_waitrequest']
CORE_IN_RP = [n for n in CORE_IN if n not in P.EP_ONLY] + RP_HIP_IN
CORE_OUT_RP = [n for n in CORE_OUT if n not in P.EP_ONLY] + RP_HIP_OUT + ['p0_int_status_o']
HP_IN = ['p0_' + n for n in ('sys_atten_button_pressed_i', 'sys_pwr_fault_det_i', 'sys_mrl_sensor_chged_i', 'sys_pre_det_chged_i', 'sys_cmd_cpled_int_i',
                             'sys_pre_det_state_i', 'sys_mrl_sensor_state_i', 'sys_eml_interlock_engaged_i')]
PAR_IN = ['p0_tx_st_data_par_i', 'p0_tx_st_hdr_par_i', 'p0_tx_st_tlp_prfx_par_i']
PAR_OUT = ['p0_rx_st_data_par_o', 'p0_rx_st_hdr_par_o', 'p0_rx_st_tlp_prfx_par_o', 'p0_rx_par_err_o', 'p0_tx_par_err_o']
# TLP Bypass (guide 3.3): no EP-only rows, no Root Port rows, no EP/RP rows (P.NOT_BP); the Hard IP reconfiguration interface is the Lite configuration space ("User Avalon-MM interface"),
# `rx_st_tlp_abort_o` ("bypass mode only") is tied 0, `tl_cfg_*` ("not valid in that mode") too; Downstream has `app_init_rst_i`
CORE_IN_BP = [n for n in CORE_IN if n not in P.EP_ONLY and n not in P.NOT_BP] + RP_HIP_IN
CORE_OUT_BP = [n for n in CORE_OUT if n not in P.EP_ONLY and n not in P.NOT_BP] + RP_HIP_OUT + ['p0_serr_out_o', 'p0_rx_st_tlp_abort_o']   # (`serr_out_o`: "BP mode: the transaction layer or data link layer errors detected by the Hard IP core trigger this signal", Tbl 67)
TIED_RP = {n: v for n, v in TIED.items() if n not in RP_HIP_OUT}
TIED_BP = {n: v for n, v in TIED_RP.items() if n != 'p0_serr_out_o'}
TIED_BP.pop('p0_rx_st_tlp_abort_o', None)   # (driven: errored TLPs are forwarded with the abort output asserted, Tbl 52)
UNREAD_BP = {}
UNREAD_RP = {n: v for n, v in UNREAD.items() if n not in RP_HIP_IN}
UNREAD_RP['p0_apps_pm_xmt_turnoff_i'] = 'PME_Turn_Off is not modelled'
UNREAD_RP['p0_app_init_rst_i'] = 'hot reset by the application is not modelled'
UNREAD_BP.update({n: v for n, v in UNREAD_RP.items() if n not in ('p0_apps_pm_xmt_turnoff_i',)})
SV_IN = {'pin_perst_n': 'PERST# (active low); with ninit_done low it releases the engines', 'ninit_done': 'active low "FPGA not configured"'}


PORT_MODES = {'endpoint': 'ep', 'root_port': 'rp', 'tl_bypass_upstream': 'up', 'tl_bypass_downstream': 'dn'}


def roles_of(c, mode):
    """The role of every port (`ep` `rp` `up` `dn`): `ftile_port_mode` and `port<k>_ftile_port_mode`. An Endpoint / Root Port IP has one role for every port (guide Tbl 10 / 5.1 Port
    Mode: Configuration Mode 0 EP/RP/BP, Mode 1 EP/BP, Mode 2 RP/BP, Mode 3 EP); only TLP Bypass mixes ports (Tbl 41: x8x8 UP/UP, UP/DN, DN/DN)."""
    m = c.get('ftile_port_mode')
    n = len(P.BIF[mode])
    base = m if m is not None else ('root_port' if P.ROLES[mode][0] == 'rp' else 'endpoint')
    out = []
    for k in range(n):
        v = c.get(f'port{k}_ftile_port_mode', base)
        if v not in PORT_MODES:
            raise SystemExit(f'gen_shell: ftile_port_mode {v}: want one of {" ".join(PORT_MODES)}')
        out.append(PORT_MODES[v])
    for key in c:
        if key.startswith('port') and key.endswith('_ftile_port_mode') and int(key[4:-len('_ftile_port_mode')]) >= n:
            raise SystemExit(f'gen_shell: {key}: mode {mode} has {n} port(s)')
    bp = [r in P.BP_ROLES for r in out]
    if any(bp):
        if 'rp' in out:
            raise SystemExit('gen_shell: TLP Bypass ports cannot be mixed with Endpoint / Root Port ports (guide 5.1; Tbl 41 mixes Upstream, Downstream and, next to an Upstream port in x8x8, Endpoint ports: EP*/UP, UP/EP*)')
        if tuple(out) not in P.BP_TOPOLOGIES.get(mode, ()):
            note = ' (Tbl 41 / Tbl 85 list an Endpoint, "TLP Bypass Off : Endpoint", only next to an Upstream port of the x8x8 mode)' if 'ep' in out else ''
            raise SystemExit(f'gen_shell: TLP Bypass {"/".join(r.upper() for r in out)} in mode {mode}: Tbl 41 has x16 UP | DN, x8x8 UP/UP, UP/DN, EP*/UP, UP/EP*, DN/DN and x4x4x4x4 UP/UP/UP/UP, DN/DN/DN/DN only{note}')
        return out
    if len(set(out)) != 1:
        raise SystemExit(f'gen_shell: the ports of an Endpoint / Root Port IP have the same role {out}: the Port Mode is one parameter of the IP (guide 5.1 "Port Mode: Root Port / Native Endpoint", '
                         'Tbl 10: Configuration Mode 0 EP/RP/BP, Mode 1 EP/BP, Mode 2 RP/BP, Mode 3 EP; only TLP Bypass, Tbl 41, mixes Upstream and Downstream ports) (Port Mode is one parameter of the IP)')
    if out[0] not in P.ROLES[mode]:
        raise SystemExit(f'gen_shell: ftile_port_mode {m} in mode {mode}: guide Tbl 10 has {"/".join(r.upper() for r in P.ROLES[mode])} there (Configuration Mode 0 x16 EP/RP/BP, Mode 1 x8x8 EP/BP, Mode 2 x4 RP/BP, Mode 3 x8 EP)')
    return out


def is_rp(c, mode):
    return roles_of(c, mode)[0] == 'rp'


def truthy(v):
    return str(v).lower() in ('1', 'true', 'yes')


def num(v, d=0):
    if v is None:
        return d
    s = str(v).strip().lower()
    return int(s, 16) if s.startswith('0x') else int(s)


def params(c, port=0):
    """(name, mode, half-period ps, MHz, parameters of the foreign core of `port`). `port<k>_<key>` overrides `<key>` for port k; the Device ID
    of port k defaults to the base Device ID + k."""
    mode = c.get('ftile_mode', 'x16')
    if mode not in P.MODES:
        raise SystemExit(f'gen_shell: ftile_mode {mode}: want one of {" ".join(P.MODES)}')
    if port >= len(P.BIF[mode]):
        raise SystemExit(f'gen_shell: mode {mode} has {len(P.BIF[mode])} port(s), not port {port}')
    cls = P.BIF[mode][port]
    role = roles_of(c, mode)[port]
    rp_role = role == 'rp'
    c = dict(c)
    for key in [k for k in c if k.startswith(f'port{port}_')]:
        c[key[len(f'port{port}_'):]] = c[key]
    if port and f'port{port}_PF0_DEVICE_ID' not in c:
        c['PF0_DEVICE_ID'] = hex(num(c.get('PF0_DEVICE_ID'), 0xe001) + port)
    lw = {'x16': 16, 'x8': int(c.get('link_width', 8)) if P.BIF[mode] == ('x8',) else 8, 'x4': 4}[cls]
    gen = int(c.get('link_gen', 4))
    if gen not in (1, 2, 3, 4):
        raise SystemExit(f'gen_shell: link_gen {gen}: the F-tile runs Gen1..Gen4')
    mhz = float(c.get('coreclkout_mhz', 400))
    half = 1e6 / (2 * mhz)
    if abs(half - round(half)) > 1e-9:
        raise SystemExit(f'gen_shell: coreclkout_mhz {mhz}: half period {half} ps is not a whole number of ps')
    p = {
        'X16': 1 if cls == 'x16' else 0, 'X4': 1 if cls == 'x4' else 0, 'AXI_WIDTH': {'x16': 512, 'x8': 256, 'x4': 128}[cls], 'CQ_ALIGN_ADDR': 0, 'RQ_ALIGN_ADDR': 0, 'STRADDLE': 0,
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
    vfs = [num(c.get(f'vf_count_pf{k}'), 0) for k in range(8)]
    if not 1 <= pfs <= 8:
        raise SystemExit(f'gen_shell: pf_count {pfs}: the shell models 1..8 physical functions')
    if any(vfs[pfs:]):
        raise SystemExit('gen_shell: vf_count_pf<n> of a PF that does not exist')
    slots = 8 if pfs > 4 else 4
    if sum(vfs) > 2048:
        raise SystemExit(f'gen_shell: {sum(vfs)} VFs: the guide has 8 PFs and 2048 VFs per SR-IOV endpoint (function offsets are 16 bits: VFs above function 255 are on further bus numbers, PCIe Base 6.0 9.2.1.2)')
    if pfs > 1 or sum(vfs):
        p['FUNCS'] = pfs
        for k in range(8):
            p[f'VF_COUNT_{k}'] = vfs[k]
        p['VF_DEVICE_ID'] = num(c.get('vf_device_id'), 0xe0f0)
        for i in range(6):
            p[f'VF_BAR{i}_SIZE'] = num(c.get(f'vf_bar{i}_size'), 65536 if i == 0 and sum(vfs) else 0)
            p[f'VF_BAR{i}_FLAGS'] = num(c.get(f'vf_bar{i}_flags'), 0)
        p['VF_MSIX_TABLE_SIZE'] = num(c.get('vf_msix_table_size'), 16)
        p['VF_MSIX_TABLE_OFFSET'] = num(c.get('vf_msix_table_offset'), 0xE000)
        p['VF_MSIX_PBA_OFFSET'] = num(c.get('vf_msix_pba_offset'), 0xF800)
    if truthy(c.get('cii_enabled', 'false')):
        p['CII'] = 1   # the Configuration Intercept Interface (guide 4.11) on every port
    if 'rtile_mode' not in c and truthy(c.get('hot_plug_enabled', 'false')):
        if not rp_role:
            raise SystemExit('gen_shell: hot_plug_enabled: the hot plug interface is Root Port only (guide 4.8)')
        p['HOT_PLUG'] = 1
    if role in P.BP_ROLES:
        p['BP'] = 1 if role == 'up' else 2
        if truthy(c.get('strip_ecrc', 'false')):
            p['STRIP_ECRC'] = 1   # "Strip ECRC: Strip off the ECRC field from the TLP payload when the TD bit is set. Note that this option is only available in the TLP-Bypass mode" (Tbl of the Configuration, Debug and Extension parameters)
        if p.get('FUNCS', 1) > 1 or sum(p.get(f'VF_COUNT_{k}', 0) for k in range(8)) or p.get('CII', 0):
            raise SystemExit('gen_shell: TLP Bypass: no SR-IOV and no CII (the application implements the configuration space; those are Endpoint interfaces)')
    if 'rtile_mode' not in c and truthy(c.get('parity_enabled', 'false')):
        p['PARITY'] = 1
    if 'rtile_mode' not in c and role not in P.BP_ROLES and truthy(c.get('strip_ecrc', 'false')):
        raise SystemExit('gen_shell: strip_ecrc: "this option is only available in the TLP-Bypass mode"')
    return c.get('Component_Name', 'ftile_pcie_0'), mode, int(round(half)), mhz, p


def opt_groups(c):
    """The optional interface groups the configuration enables: `rx_abort_ports` (the RX TLP abort output, guide 4.4.2 Tbl 52) and
    `byte_parity_ports` ("Enable Byte Parity Ports on Avalon-ST Interface", guide 5.1: rx_st_{data,hdr,tlp_prfx}_par_o, rx_par_err_o,
    tx_st_{data,hdr,tlp_prfx}_par_i, tx_par_err_o)."""
    return tuple(g for g, k in (('abort', 'rx_abort_ports'), ('parity', 'byte_parity_ports'), ('phyrc', 'phy_reconfig_enabled')) if truthy(c.get(k, 'false')))


def is_cii(p):
    return p.get('CII', 0) != 0


def is_sriov(p):
    return sum(p.get(f'VF_COUNT_{k}', 0) for k in range(8)) > 0


def decl(d, wd):
    return f'{d} wire' + (f' [{wd - 1}:0]' if wd > 1 else '')


def pk(n, k):
    """The name of per-port signal `n` (written p0_...) for port k."""
    return f'p{k}_{n[3:]}' if n.startswith('p0_') else n


def generate(cfg_path, out_path):
    c = json.load(open(cfg_path))
    name, mode, half, mhz, p0 = params(c)
    nports = len(P.BIF[mode])
    plist = [p0] + [params(c, k)[4] for k in range(1, nports)]
    if not re.fullmatch(r'[A-Za-z_]\w*', name):
        raise SystemExit(f'gen_shell: Component_Name {name!r} is not a module name')
    sriov = any(is_sriov(p) for p in plist)
    cii = any(is_cii(p) for p in plist)
    roles = roles_of(c, mode)
    rp = roles[0] == 'rp'
    bpm = any(r in P.BP_ROLES for r in roles)
    if rp and (sriov or cii or any(p.get('FUNCS', 1) > 1 for p in plist)):
        raise SystemExit(f'gen_shell: a Root Port has one PF, no SR-IOV and no CII (guide 3.2.1)')
    if bpm and (sriov or cii or any(p.get('FUNCS', 1) > 1 for p in plist)):
        raise SystemExit('gen_shell: TLP Bypass: no SR-IOV and no CII on any port of the IP, the Endpoint port next to an Upstream port included `[I]` (the Bypass port has none: one signature for both)')
    hp = rp and plist[0].get('HOT_PLUG', 0) != 0
    par = plist[0].get('PARITY', 0) != 0
    for k, p in enumerate(plist):
        if roles[k] == 'rp':
            p['RP'] = 1
    if len(set(roles)) > 1:
        # the foreign modules of the ports share one signature, parameters included: an Endpoint port next to a Bypass port has the Bypass parameters (BP, STRIP_ECRC) at 0
        keys = list(dict.fromkeys(k for p in plist for k in p))
        for k in range(nports):
            plist[k] = {n: plist[k].get(n, 0) for n in keys}
    opt = tuple(dict.fromkeys(opt_groups(c) + (('parity',) if par else ())))
    rows = [(n, d, w) for n, d, w, _ in P.ports(mode, sriov, False, cii, rp, hp, par, roles, opt)]
    par_gen = {}   # the byte parity of the RX buses generated in the shell (the parity group without the core's own parity: main's behaviour)
    if 'parity' in opt and not par:
        par_gen = dict(P.PARITY_OF)
    role_tied = lambda role: dict(TIED_BP) if role in P.BP_ROLES else dict(TIED_RP) if role == 'rp' else dict(TIED)
    role_unread = lambda role: {n: v for n, v in UNREAD_BP.items() if n != 'p0_app_init_rst_i'} if role in P.BP_ROLES else dict(UNREAD_RP) if role == 'rp' else dict(UNREAD)
    # the per-port lists of a bifurcated IP: the same ports under the prefix of each port; in an IP whose ports have different roles every port's foreign module has the union
    # (the foreign modules of all ports have one signature: the simulator links them to one Rust entry point); a port the port's role does not have is a wire of the shell's own
    base_in = [(CORE_IN_BP + (['p0_app_init_rst_i'] if r == 'dn' else []) if r in P.BP_ROLES else CORE_IN_RP if r == 'rp' else CORE_IN) + (CII_IN if cii else []) + (HP_IN if hp else []) + (PAR_IN if par else []) for r in roles]
    base_out = [(CORE_OUT_BP if r in P.BP_ROLES else CORE_OUT_RP if r == 'rp' else CORE_OUT) + (CII_OUT if cii else []) + (PAR_OUT if par else []) for r in roles]
    if len(set(roles)) > 1:
        uin = list(dict.fromkeys(n for b in base_in for n in b))
        uout = list(dict.fromkeys(n for b in base_out for n in b))
        base_in, base_out = [uin] * nports, [uout] * nports
    core_in_k = [[pk(n, k) for n in base_in[k]] for k in range(nports)]
    core_out_k = [[pk(n, k) for n in base_out[k]] for k in range(nports)]
    dirs = {n: d for n, d, _ in rows}
    allw = {n: w for n, _, w, _ in P.ports(mode, True, True, True, False, True, True, ['ep'] * nports)}
    # (Ports 1.. have no 10-bit tag port: a wire of its own, the foreign module has one signature for every port)
    hidden = [n for lst in core_out_k for n in lst if n not in dirs]
    extra_in = [n for lst in core_in_k for n in lst if n not in dirs]
    core_out = [n for lst in core_out_k for n in lst if n in dirs]
    core_in = [n for lst in core_in_k for n in lst if n in dirs]
    t_all, u_all = {}, {}
    for k in range(nports):
        tied, unread = role_tied(roles[k]), role_unread(roles[k])
        if len(set(roles)) > 1:
            # (one signature for every port: a name the union makes the core drive / read is no tie-off of the port's own role)
            tied = {n: v for n, v in tied.items() if pk(n, k) not in core_out}
            unread = {n: v for n, v in unread.items() if pk(n, k) not in core_in}
        # optional groups (tools/ftile/ports.py OPT_GROUPS): the abort output and, without the core's own parity logic, the parity error outputs are tied 0 (an abort happens in TLP
        # Bypass mode only, the model has no parity error); the TX byte parity inputs are not read ("By default, the PCIe Hard IP generates the parity for the TX ...: any parity bytes
        # provided on these signals will not be used", Tbl 56); with the core's parity logic (`parity_enabled`) tx_par_err_o / rx_par_err_o are driven by it (FT-PA-01 / FT-PA-02)
        if 'abort' in opt and roles[k] not in P.BP_ROLES:
            tied['p0_rx_st_tlp_abort_o'] = 'TLP Bypass mode only (an ECRC error aborts a TLP there); never asserted'
        if 'parity' in opt and not par:
            tied['p0_rx_par_err_o'] = 'the model has no parity error'
            tied['p0_tx_par_err_o'] = 'the model has no parity error'
            for n in ('p0_tx_st_data_par_i', 'p0_tx_st_hdr_par_i', 'p0_tx_st_tlp_prfx_par_i'):
                unread[n] = 'the IP generates the TX parity itself (Tbl 56)'
        if 'phyrc' in opt:
            # the PHY reconfiguration interface (Tbl 5-22) is shared by the ports; the shell has no PHY: reads return 0, writes are accepted and ignored
            for n in ('xcvr_reconfig_readdata', 'xcvr_reconfig_readdatavalid', 'xcvr_reconfig_waitrequest'):
                tied[n] = 'no PHY: the PHY reconfiguration interface reads 0 and never waits'
            for n in ('xcvr_reconfig_clk', 'xcvr_reconfig_address', 'xcvr_reconfig_read', 'xcvr_reconfig_write', 'xcvr_reconfig_writedata'):
                unread[n] = 'no PHY'
        if sriov:
            for r in P.R:
                if r['flag'] == 'sr':
                    (tied if r['dir'] == 'output' else unread)[r['name']] = 'VF error flag interface: not modelled'
        for n, v in tied.items():
            t_all[pk(n, k) if (k == 0 or n.startswith('p0_')) else n] = v
        for n, v in unread.items():
            u_all[pk(n, k) if (k == 0 or n.startswith('p0_')) else n] = v
    sv_out = {'coreclkout_hip': 'free-running at coreclkout_mhz'}
    for k in range(nports):
        for n in par_gen:
            sv_out[pk(n, k)] = 'byte parity of the RX bus, generated in the shell'
    for k in range(nports):
        sv_out[f'p{k}_pin_perst_n'] = 'the pin_perst_n input, passed through'
    width = {n: w for n, _, w in rows}
    t_all = {n: v for n, v in t_all.items() if n in dirs}
    u_all = {n: v for n, v in u_all.items() if n in dirs}
    for n, d, _ in rows:
        sets = [n in core_out, n in sv_out, n in t_all] if d == 'output' else [n in core_in, n in u_all, n in SV_IN]
        if sum(sets) != 1:
            raise SystemExit(f'gen_shell: port {n} ({d}) is {"unaccounted for" if sum(sets) == 0 else "claimed twice"}')
    for n in core_out + core_in + list(t_all) + list(u_all) + list(sv_out) + list(SV_IN):
        if n not in dirs:
            raise SystemExit(f'gen_shell: {n} is not a port of the table')
    seg = {'x16': 'two 256-bit segments, 512-bit data', 'x8': 'one 256-bit segment', 'x4': 'one 128-bit segment'}
    L = [f'// {name}: Intel F-tile Avalon-ST IP for PCI Express shell for Carcilator. GENERATED by tools/ftile/gen_shell.py from {os.path.basename(cfg_path)};',
         '// do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.', '//',
         f'// Configuration: {mode} ({"; ".join(f"port {k}: {seg[cls]}, Gen{plist[k]["LINK_GEN"]} x{plist[k]["LINK_WIDTH"]}" for k, cls in enumerate(P.BIF[mode]))}), '
         f'coreclkout_hip {mhz:g} MHz{", ROOT PORT mode" if rp else ""}. Ports: docs/ref/intel_ftile_ports.md (Intel/Altera 683140 UG-20331 2026.10.08).',
         '// Behind the ports: crates/ftile-carc (FtileCore, a Carcilator foreign module, one per port) on the pcie4 transaction core: the endpoint engine linked to',
         ('// a root-complex engine that tunnels the root port application\'s TLPs to the device (a Root Port: the user logic is the root port, the model is the device behind it);'
          if rp else '// a root-complex engine running the host program chosen with +PCIE4_HOST=<name> (a port of a bifurcated IP: +PORT<n>_PCIE4_HOST=<name>);'),
         '// +FTILE_CHECK runs the Avalon-ST protocol checker.',
         '//', '// Port roles: ' + ' '.join(roles) + ('  (ep Endpoint, rp Root Port, up / dn TLP Bypass Upstream / Downstream: the user logic is the Transaction Layer)' if bpm else ''), '//', '// Outputs tied to 0:']
    for n in [r[0] for r in rows if r[0] in t_all]:
        L.append(f'//   {n:<40} {t_all[n]}')
    L.append('// Inputs not read:')
    for n in [r[0] for r in rows if r[0] in u_all]:
        L.append(f'//   {n:<46} {u_all[n]}')
    L += ['', '`timescale 1ps/1ps', '']
    for k in range(nports):
        p = dict(plist[k])
        if nports > 1:
            p['PORT'] = k
            p['NPORTS'] = nports
        core_ports = ([('input', 'coreclkout_hip', 1), ('input', 'sys_reset_n', 1)] + [('input', n, width.get(n) or allw.get(n) or 8) for n in core_in_k[k]]
                      + [('output', n, width.get(n) or allw.get(n) or 8) for n in core_out_k[k]])
        cname = f'{name}_core' if nports == 1 else f'{name}_core_p{k}'
        L.append('(* carc_foreign = "ftile_carc::FtileCore", carc_clock = "coreclkout_hip" *)')
        L.append(f'module {cname}')
        L.append('#(')
        pl = list(p.items())
        for i, (pn, pv) in enumerate(pl):
            L.append(f'  parameter longint {pn} = {pv}' + (',' if i + 1 < len(pl) else ''))
        L.append(')')
        L.append('(')
        for i, (d, n, wd) in enumerate(core_ports):
            L.append(f'  {decl(d, wd)} {n}' + (',' if i + 1 < len(core_ports) else ''))
        L += [');', 'endmodule', '']
        plist[k] = p
    L += [f'module {name} (']
    for k, (n, d, _) in enumerate(rows):
        L.append(f'  {decl(d, width[n])} {n}' + (',' if k + 1 < len(rows) else ''))
    L += [');', '', f'  // coreclkout_hip: free-running at {mhz:g} MHz (one clock for every port: guide F.2 Constraint 1)', '  reg clk_r = 1\'b0;', f'  always #{half} clk_r = ~clk_r;',
          '  assign coreclkout_hip = clk_r;']
    for k in range(nports):
        L.append(f'  assign p{k}_pin_perst_n = pin_perst_n;')
    for n in hidden:
        L.append(f'  wire [{(allw.get(n) or 8) - 1}:0] {n};   // a port of the foreign module this port\'s role / controller does not have (10-bit tags on the x8 / x4 controllers, ...): one signature for every port')
    for n in extra_in:
        L.append(f"  wire{' [' + str((allw.get(n) or 8) - 1) + ':0]' if (allw.get(n) or 8) > 1 else ''} {n} = {allw.get(n) or 8}'d0;   // an input of the foreign module this port\'s role does not have: tied 0")
    L += ['  // the engines run once PERST# is released and the device is configured', '  wire sys_reset_n = (pin_perst_n === 1\'b1) && (ninit_done === 1\'b0);', '']
    for k in range(nports):
        p = plist[k]
        cname = f'{name}_core' if nports == 1 else f'{name}_core_p{k}'
        core_ports = ([('input', 'coreclkout_hip', 1), ('input', 'sys_reset_n', 1)] + [('input', n, width.get(n) or allw.get(n) or 8) for n in core_in_k[k]]
                      + [('output', n, width.get(n) or allw.get(n) or 8) for n in core_out_k[k]])
        L.append(f'  {cname} #(')
        pl = list(p.items())
        for i, (pn, pv) in enumerate(pl):
            L.append(f'    .{pn}({pv})' + (',' if i + 1 < len(pl) else ''))
        L.append(f'  ) {"core" if nports == 1 else f"core_p{k}"} (')
        for i, (d, n, wd) in enumerate(core_ports):
            L.append(f'    .{n}({n})' + (',' if i + 1 < len(core_ports) else ''))
        L += ['  );', '']
    for n in [r[0] for r in rows if r[0] in t_all]:
        L.append(f'  assign {n} = {width[n]}\'d0;')
    # RX byte parity (guide 4.4.2 Tbl 52): bit i is the parity of byte i of the bus (the guide does not give the polarity: [I] even, the XOR of the byte)
    for k in range(nports):
        for par, bus in par_gen.items():
            L.append(f'  generate for (genvar i = 0; i < {width[pk(par, k)]}; i = i + 1) begin : g_{pk(par, k)}')
            L.append(f'    assign {pk(par, k)}[i] = ^{pk(bus, k)}[8*i +: 8];')
            L.append('  end endgenerate')
    L.append('endmodule')
    open(out_path, 'w').write('\n'.join(L) + '\n')
    return name, mode


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    n, m = generate(sys.argv[1], sys.argv[2])
    print(f'gen_shell: {sys.argv[2]}: module {n}, {m}')
