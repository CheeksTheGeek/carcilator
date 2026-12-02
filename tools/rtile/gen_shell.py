#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the Intel R-tile Avalon-ST shell (docs/ref/intel_rtile_ports.md): a module with the IP's name and exactly the port list of the
table (tools/rtile/ports.py) for the configured mode, containing coreclkout_hip and slow_clk generation, the PERST/ninit_done reset
conversion, the tie-offs listed in the header and the `rtile_carc::RtileCore` foreign instance (crate rtile-carc), one per port of a bifurcated IP.

Usage: gen_shell.py <config.json> <out.sv>
Config (flat JSON): Component_Name, rtile_mode (x8 | x16 | x16w | 2x8 | 4x4 | 2x8w | 4x4w), coreclkout_mhz, link_gen (1..4: Gen5 runs as Gen4 [I]), PF0_VENDOR_ID, PF0_DEVICE_ID,
PF0_SUBSYSTEM_*, PF0_CLASS_CODE, pf0_bar<i>_size / pf0_bar<i>_flags, msi / msix / interrupt-pin / dsn fields as the P-tile samples; pf_count /
vf_count_pf<n> / vf_device_id / vf_bar<i>_size (SR-IOV, Ports 0 and 1), cii_enabled; `port<k>_<key>` overrides `<key>` for port k of a bifurcated IP
(the Device ID of port k defaults to the base Device ID + k). `rtile_port_mode`: `endpoint` (default) or `root_port` (the guide's Port Mode parameter; one role for every
port of an IP: the user's logic is the root port and the model the device behind it; no SR-IOV, no CII, no FLR / interrupt / MSI-pending ports: tools/rtile/ports.py);
`tl_bypass_upstream` / `tl_bypass_downstream` (guide 3.3, Tbl 42: the user's logic is the Transaction Layer; the x8/x8 topology may mix the two roles per port with `port<k>_rtile_port_mode`).
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import ports as P  # noqa: E402
import importlib.util  # noqa: E402

# the P-tile generator's configuration parameters (vendor/device ID, BARs, MSI, MSI-X, SR-IOV, ...) are shared; it only uses P.MODES / P.BIF of its own `ports`
_spec = importlib.util.spec_from_file_location('ptile_gen_shell', os.path.join(HERE, '..', 'ptile', 'gen_shell.py'))
GP = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(GP)

CORE_IN_T = (['p0_rx_st_ready_i'] + [f'p0_tx_st<N>_{s}_i' for s in ('data', 'hdr', 'prefix', 'sop', 'eop', 'dvalid', 'hvalid', 'pvalid')]
             + [f'p0_rx_st_{k}crdt_{s}_i' for k in 'hd' for s in ('update', 'update_cnt', 'init')] + [f'p0_tx_st_{k}crdt_init_ack_i' for k in 'hd']
             + ['p0_app_int_i', 'p0_hip_reconfig_address_i', 'p0_hip_reconfig_read_i', 'p0_flr_completed_pf_i',
                'p0_flr_completed_vf_i', 'p0_flr_completed_pf_num_i', 'p0_flr_completed_vf_num_i'])
CORE_OUT_T = ([f'p0_rx_st<N>_{s}_o' for s in ('data', 'hdr', 'prefix', 'sop', 'eop', 'dvalid', 'hvalid', 'pvalid', 'empty', 'bar', 'pfnum', 'vfnum', 'vfactive')]
              + ['p0_tx_st_ready_o'] + [f'p0_rx_st_{k}crdt_init_ack_o' for k in 'hd'] + [f'p0_tx_st_{k}crdt_{s}_o' for k in 'hd' for s in ('update', 'update_cnt', 'init')]
              + ['p0_app_int_ready_o', 'p0_msi_pnd_ready_o', 'p0_hip_reconfig_readdata_o', 'p0_hip_reconfig_readdatavalid_o', 'p0_hip_reconfig_waitrequest_o',
                 'p0_serr_out_o', 'p0_link_up_o', 'p0_dl_up_o', 'p0_ltssm_state_delay_o', 'p0_reset_status_n_o', 'p0_slow_reset_status_n_o', 'p0_ip_rst_n_o', 'p0_flr_rcvd_pf_o',
                 'p0_flr_rcvd_vf_o', 'p0_flr_rcvd_pf_num_o', 'p0_flr_rcvd_vf_num_o'])
CII_IN = ['p0_cii_override_en_i', 'p0_cii_override_din_i', 'p0_cii_halt_i']
CII_OUT = ['p0_cii_req_o', 'p0_cii_hdr_poisoned_o', 'p0_cii_hdr_first_be_o', 'p0_cii_func_num_o', 'p0_cii_wr_vf_active_o', 'p0_cii_vf_num_o',
           'p0_cii_wr_o', 'p0_cii_addr_o', 'p0_cii_dout_o']
# Root Port mode (guide Tbl 2: EP / RP / BP): the EP-only ports are absent (P.EP_ONLY), the Hard IP reconfiguration interface's write side is read (the application programs the
# Root Port's own configuration space through it), `irq_status_o` is tied 0 (the device behind the Root Port never raises a legacy interrupt), the RP-only inputs are not read
CORE_IN_RP = [n for n in CORE_IN_T if n not in P.EP_ONLY] + ['p0_hip_reconfig_write_i', 'p0_hip_reconfig_writedata_i', 'p0_apps_pm_xmt_turnoff_i', 'p0_app_init_rst_i']
CORE_OUT_RP = [n for n in CORE_OUT_T if n not in P.EP_ONLY] + ['p0_irq_status_o']
# TL Bypass (guide 3.3): no EP-only ports, no Root Port-only ports; the application writes the capability registers back through the reconfiguration interface (Tbl 45);
# Downstream also has `app_init_rst_i` (Tbl 75), Upstream the MSI pending interface (Tbl 66 / 74 "EP/BP")
CORE_IN_BP = [n for n in CORE_IN_T if n not in P.EP_ONLY] + ['p0_hip_reconfig_write_i', 'p0_hip_reconfig_writedata_i']
CORE_OUT_BP = [n for n in CORE_OUT_T if n not in P.EP_ONLY]
HP_IN = ['p0_sys_atten_button_pressed_i', 'p0_sys_pwr_fault_det_i', 'p0_sys_cmd_cpled_int_i', 'p0_sys_pre_det_state_i', 'p0_sys_mrl_sensor_state_i', 'p0_sys_eml_interlock_engaged_i']
PAR_IN = [f'p0_tx_st<N>_{s}_par_i' for s in ('data', 'hdr', 'prefix')]
PAR_OUT = [f'p0_rx_st<N>_{s}_par_o' for s in ('data', 'hdr', 'prefix')]
PTM_IN = ['p0_ptm_manual_update_i']
PTM_OUT = ['p0_ptm_context_valid_o', 'p0_clk_updated_o', 'p0_ptm_local_clock_o']
SV_OUT = {'coreclkout_hip': 'free-running at coreclkout_mhz', 'slow_clk': 'coreclkout_hip / 2', 'pin_perst_n_o': 'the pin_perst_n input, passed through'}
TIED = {
    'tx_p_out': 'the link is inside the core (two engines exchanging lanes in Rust)', 'tx_n_out': 'the link is inside the core',
}
UNREAD = {
    'refclk0': 'no PHY', 'refclk1': 'no PHY', 'rx_p_in': 'the link is inside the core', 'rx_n_in': 'the link is inside the core',
    'p0_cold_perst_n_i': 'per-controller resets are not modelled', 'p0_warm_perst_n_i': '-',
    'p0_msi_pnd_func_i': 'MSI pending bits are accepted (p0_msi_pnd_ready_o is always high) and not modelled', 'p0_msi_pnd_addr_i': '-', 'p0_msi_pnd_byte_i': '-',
    'p0_hip_reconfig_write_i': 'writes through the reconfiguration interface are accepted and ignored', 'p0_hip_reconfig_writedata_i': '-',
}
TIED_RP = dict(TIED)
UNREAD_RP = {n: v for n, v in UNREAD.items() if n not in ('p0_hip_reconfig_write_i', 'p0_hip_reconfig_writedata_i') and n not in P.EP_ONLY}
SV_IN = {'pin_perst_n': 'PERST# (active low); with ninit_done low it releases the engines', 'ninit_done': 'active low "FPGA not configured"'}


def pk(n, k):
    """The name of per-port signal `n` (written p0_...) for port k."""
    return f'p{k}_{n[3:]}' if n.startswith('p0_') else n


PORT_MODES = {'endpoint': 'ep', 'root_port': 'rp', 'tl_bypass_upstream': 'up', 'tl_bypass_downstream': 'dn'}


def roles_of(c):
    """The role of every port (`ep` `rp` `up` `dn`). The guide has the Port Mode as one top-level parameter of the IP ("Port Mode: Native Endpoint / Root Port / Downstream / Upstream:
    Specifies the port type", 5.1) and lists every native topology as EP/RP/BP per port (Tbl 2, Tbl 3) without allowing a mix; the only per-port mixes are in TL Bypass (Tbl 42: x8/x8
    UP/UP, UP/DN, DN/UP, DN/DN; x16 UP or DN; x4/x4/x4/x4 all UP or all DN)."""
    mode = c.get('rtile_mode', 'x16')
    if mode not in P.MODES:
        raise SystemExit(f'gen_shell: rtile_mode {mode}: want one of {" ".join(P.MODES)}')
    base = c.get('rtile_port_mode', 'endpoint')
    out = []
    for k in range(len(P.BIF[mode])):
        v = c.get(f'port{k}_rtile_port_mode', base)
        if v not in PORT_MODES:
            raise SystemExit(f'gen_shell: rtile_port_mode {v}: want one of {" ".join(PORT_MODES)}')
        out.append(PORT_MODES[v])
    for key in c:
        if key.startswith('port') and key.endswith('_rtile_port_mode') and int(key[4:-len('_rtile_port_mode')]) >= len(out):
            raise SystemExit(f'gen_shell: {key}: mode {mode} has {len(out)} port(s)')
    bp = [r in P.BP_ROLES for r in out]
    if any(bp):
        if not all(bp):
            raise SystemExit('gen_shell: TL Bypass ports cannot be mixed with Endpoint / Root Port ports (guide 5.1: one Port Mode for the IP; Tbl 42 mixes Upstream and Downstream ports only)')
        if mode not in P.BP_MODES:
            raise SystemExit(f'gen_shell: TL Bypass in mode {mode}: Tbl 42 has x16 (UP | DN), x8/x8 and x4/x4/x4/x4 only')
        if mode in ('4x4', '4x4w') and len(set(out)) != 1:
            raise SystemExit('gen_shell: TL Bypass x4/x4/x4/x4: Tbl 42 has UP/UP/UP/UP and DN/DN/DN/DN only (no mixed roles)')
    elif len(set(out)) != 1:
        raise SystemExit(f'gen_shell: the ports of an Endpoint / Root Port IP have the same role {out}: the Port Mode is one parameter of the IP (guide 5.1); only TL Bypass, Tbl 42, mixes Upstream '
                         'and Downstream ports')
    return out


def is_rp(c):
    return roles_of(c)[0] == 'rp'


def params(c, port=0):
    """(name, mode, half-period ps, MHz, parameters of the foreign core of `port`). `port<k>_<key>` overrides `<key>` for port k; the Device ID of port k
    defaults to the base Device ID + k."""
    mode = c.get('rtile_mode', 'x16')
    if mode not in P.MODES:
        raise SystemExit(f'gen_shell: rtile_mode {mode}: want one of {" ".join(P.MODES)}')
    if port >= len(P.BIF[mode]):
        raise SystemExit(f'gen_shell: mode {mode} has {len(P.BIF[mode])} port(s), not port {port}')
    cls = P.BIF[mode][port]
    pc = dict(c)
    for key in [k for k in pc if k.startswith(f'port{port}_')]:
        pc[key[len(f'port{port}_'):]] = pc[key]
    if port and f'port{port}_PF0_DEVICE_ID' not in c:
        pc['PF0_DEVICE_ID'] = hex(GP.num(c.get('PF0_DEVICE_ID'), 0xe010) + port)
    pc['ptile_mode'] = 'x16' if cls in ('x16', 'x16w') else 'x8'
    pc['link_width'] = P.CLS_LANES[cls]
    pc.setdefault('coreclkout_mhz', 400)
    pc.setdefault('link_gen', 4)
    name, _, half, mhz, p = GP.params(pc)
    p['LINK_WIDTH'] = P.CLS_LANES[cls]
    p['X16'] = 1 if cls in ('x16', 'x16w') else 0
    p['X4'] = 1 if cls in ('x4', 'x4w') else 0
    p['AXI_WIDTH'] = {'x16': 512, 'x16w': 512, 'x8': 256, 'x4': 128, 'x8w': 512, 'x4w': 256}[cls]   # (the inner core's width is set by RtileCfg::new from the mode)
    p['NSEG'] = P.NSEG[cls]
    p['RT_MODE'] = {'x8': 0, 'x16': 1, 'x16w': 2, 'x4': 3, 'x8w': 4, 'x4w': 5}[cls]
    role = roles_of(c)[port]
    if role == 'rp':
        if is_sriov(p) or is_cii(p) or p.get('FUNCS', 1) > 1:
            raise SystemExit('gen_shell: rtile_port_mode root_port: a Root Port has one PF, no SR-IOV and no CII (guide 3.2.1, Tbl 15, Tbl 72)')
        p['RP'] = 1
        if GP.truthy(c.get('hot_plug_enabled', 'false')):
            p['HOT_PLUG'] = 1
    if role in P.BP_ROLES:
        if is_sriov(p) or is_cii(p) or p.get('FUNCS', 1) > 1:
            raise SystemExit('gen_shell: TL Bypass: no SR-IOV and no CII (the guide has them in Endpoint mode: Tbl 15, Tbl 72; the application implements the configuration space)')
        if GP.truthy(c.get('hot_plug_enabled', 'false')):
            raise SystemExit('gen_shell: TL Bypass: no hot plug interface (the guide has it in Root Port mode only, Tbl 64: "RP"): the application implements the Slot registers')
        p['BP'] = 1 if role == 'up' else 2
        if GP.truthy(c.get('strip_ecrc', 'false')):
            p['STRIP_ECRC'] = 1   # "Strip ECRC ... this option is only available in this tab when the IP is put in TL Bypass mode" (3.3.4.5)
    if GP.truthy(c.get('parity_enabled', 'false')):
        p['PARITY'] = 1
    if role not in P.BP_ROLES and GP.truthy(c.get('strip_ecrc', 'false')):
        raise SystemExit('gen_shell: strip_ecrc: "this option is only available in this tab when the IP is put in TL Bypass mode" (683501 3.3.4.5)')
    if GP.truthy(c.get('ptm_enabled', 'false')):
        if role != 'ep':
            raise SystemExit('gen_shell: ptm_enabled: PTM is Endpoint only (guide 4.3.2)')
        if port >= P.PTM_PORTS or mode not in ('x8', 'x16', 'x16w', '2x8', '2x8w'):
            raise SystemExit(f'gen_shell: ptm_enabled: PTM is on Ports 0 and 1 in Configuration Mode 0 (1x16) or 1 (2x8) only (guide 4.3.2), not port {port} of {mode}')
        p['PTM'] = 1
        p['CLK_PS'] = 2 * half
    if is_sriov(p) and port >= 2:
        raise SystemExit(f'gen_shell: SR-IOV on port {port}: the guide has it on Ports 0 and 1 only (3.2.1, Tbl 15)')
    return c.get('Component_Name', 'rtile_pcie_0'), mode, half, mhz, p


def is_cii(p):
    return p.get('CII', 0) != 0


def is_sriov(p):
    return sum(p.get(f'VF_COUNT_{k}', 0) for k in range(8)) > 0


def decl(d, wd):
    return f'{d} wire' + (f' [{wd - 1}:0]' if wd > 1 else '')


def generate(cfg_path, out_path):
    c = json.load(open(cfg_path))
    name, mode, half, mhz, p0 = params(c)
    nports = len(P.BIF[mode])
    plist = [p0] + [params(c, k)[4] for k in range(1, nports)]
    if not re.fullmatch(r'[A-Za-z_]\w*', name):
        raise SystemExit(f'gen_shell: Component_Name {name!r} is not a module name')
    sriov = any(is_sriov(p) for p in plist)
    cii = any(is_cii(p) for p in plist)
    roles = roles_of(c)
    rp = roles[0] == 'rp'
    hp = rp and plist[0].get('HOT_PLUG', 0) != 0
    par = plist[0].get('PARITY', 0) != 0
    ptm = plist[0].get('PTM', 0) != 0
    rows = [(n, d, w) for n, d, w, _ in P.ports(mode, sriov, False, cii, rp, hp, par, ptm, roles)]
    width = {n: w for n, _, w in rows}
    dirs = {n: d for n, d, _ in rows}
    role_tied = lambda role: dict(TIED_RP) if role in ('rp', 'up', 'dn') else dict(TIED)
    role_unread = lambda role: ({n: v for n, v in UNREAD.items() if n not in ('p0_hip_reconfig_write_i', 'p0_hip_reconfig_writedata_i')} if role == 'up'
                                else dict(UNREAD_RP) if role in ('rp', 'dn') else dict(UNREAD))
    for r in P.R:
        if r['flag'] == 'sr' and sriov:
            pass
    base_in, base_out = [], []
    for k, cls in enumerate(P.BIF[mode]):
        role = roles[k]
        cin = CORE_IN_RP if role == 'rp' else CORE_IN_BP + (['p0_app_init_rst_i'] if role == 'dn' else []) if role in P.BP_ROLES else CORE_IN_T
        cout = CORE_OUT_RP if role == 'rp' else CORE_OUT_BP + (['p0_msi_pnd_ready_o'] if role == 'up' else []) if role in P.BP_ROLES else CORE_OUT_T
        base_in.append(cin + (CII_IN if cii else []) + (HP_IN if hp else []) + (PAR_IN if par else []) + (PTM_IN if ptm else []))
        base_out.append(cout + (CII_OUT if cii else []) + (PAR_OUT if par else []) + (PTM_OUT if ptm else []))
    # the foreign modules of all ports share one signature (one Rust type): in an IP whose ports have different roles every port's module has the union of the ports of the roles,
    # the ones the port does not have (Ports 2 and 3 have no MSI pending ready output, a TL Bypass Upstream port no `app_init_rst_i`, ...) are wires of the shell's own (inputs tied 0)
    if len(set(roles)) > 1:
        uin = list(dict.fromkeys(n for b in base_in for n in b))
        uout = list(dict.fromkeys(n for b in base_out for n in b))
        base_in, base_out = [uin] * nports, [uout] * nports
    core_in_k = [[pk(n, k) for t in base_in[k] for n in P.seg_names(t, cls)] for k, cls in enumerate(P.BIF[mode])]
    core_out_k = [[pk(n, k) for t in base_out[k] for n in P.seg_names(t, cls)] for k, cls in enumerate(P.BIF[mode])]
    allw = {n: w for n, _, w, _ in P.ports(mode, True, True, True, False, True, True, True, ['ep'] * nports)}
    hidden = [n for lst in core_out_k for n in lst if n not in dirs]
    extra_in = [n for lst in core_in_k for n in lst if n not in dirs]
    core_in = [n for lst in core_in_k for n in lst if n in dirs]
    core_out = [n for lst in core_out_k for n in lst if n in dirs]
    t_all, u_all = {}, {}
    for k, cls in enumerate(P.BIF[mode]):
        tied, unread = role_tied(roles[k]), role_unread(roles[k])
        if sriov:
            for r in P.R:
                if r['flag'] == 'sr':
                    (tied if r['dir'] == 'output' else unread)[r['name']] = 'VF error flag interface: not modelled'
        for n, v in tied.items():
            t_all[pk(n, k) if k == 0 or n.startswith('p0_') else n] = v
        for n, v in unread.items():
            u_all[pk(n, k) if k == 0 or n.startswith('p0_') else n] = v
    t_all = {n: v for n, v in t_all.items() if n in dirs}
    u_all = {n: v for n, v in u_all.items() if n in dirs}
    for n, d, _ in rows:
        sets = [n in core_out, n in SV_OUT, n in t_all] if d == 'output' else [n in core_in, n in u_all, n in SV_IN]
        if sum(sets) != 1:
            raise SystemExit(f'gen_shell: port {n} ({d}) is {"unaccounted for" if sum(sets) == 0 else "claimed twice"}')
    for n in core_out + core_in + list(t_all) + list(u_all) + list(SV_OUT) + list(SV_IN):
        if n not in dirs:
            raise SystemExit(f'gen_shell: {n} is not a port of the table')
    seg = {'x8': 'one 256-bit segment', 'x16': 'two 256-bit segments', 'x16w': 'four 256-bit segments', 'x4': 'one 128-bit segment', 'x8w': 'two 256-bit segments (double-width)', 'x4w': 'two 128-bit segments (double-width)'}
    L = [f'// {name}: Intel R-tile Avalon-ST IP for PCI Express shell for Carcilator. GENERATED by tools/rtile/gen_shell.py from {os.path.basename(cfg_path)};',
         '// do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.', '//',
         f'// Configuration: {mode} ({"; ".join(f"port {k}: {seg[cls]}, Gen{plist[k]["LINK_GEN"]} x{plist[k]["LINK_WIDTH"]}" for k, cls in enumerate(P.BIF[mode]))}), '
         f'coreclkout_hip {mhz:g} MHz. Ports: docs/ref/intel_rtile_ports.md (Intel/Altera 683501 v26.1.1).',
         '// Behind the ports: crates/rtile-carc (RtileCore, a Carcilator foreign module, one per port) on the pcie4 transaction core (through the bridge shared with the',
         '// P-tile shell): ' + ('the endpoint engine linked to a root-complex engine running the host program chosen with +PCIE4_HOST=<name> (a port of a bifurcated IP:' if roles[0] == 'ep' else
                                'the endpoint engine linked to a root-complex engine that tunnels the root port application\'s TLPs to the device (ROOT PORT mode: the user logic is the root port,' if rp else
                                'TL BYPASS: the user logic is the Transaction Layer (a Downstream port: the endpoint engine behind it as in Root Port mode, the TLPs forwarded as they are; an Upstream port: a root complex'),
         '// +PORT<n>_PCIE4_HOST=<name>); +RTILE_CHECK runs the Avalon-ST protocol checker.' if roles[0] == 'ep' else '// the model is the device behind it); +RTILE_CHECK runs the Avalon-ST protocol checker.' if rp else
         '// model that enumerates the user logic with Configuration TLPs); +RTILE_CHECK runs the Avalon-ST protocol checker.', '//',
         '// Port roles: ' + ' '.join(roles) + ('  (ep Endpoint, rp Root Port, up / dn TL Bypass Upstream / Downstream: the user logic is the Transaction Layer)' if len(set(roles)) > 1 or roles[0] in P.BP_ROLES else ''), '//', '// Outputs tied to 0:']
    for n in [r[0] for r in rows if r[0] in t_all]:
        L.append(f'//   {n:<40} {t_all[n]}')
    L.append('// Inputs not read:')
    for n in [r[0] for r in rows if r[0] in u_all]:
        L.append(f'//   {n:<46} {u_all[n]}')
    L += ['', '`timescale 1ps/1ps', '']

    def core_ports(k):
        return ([('input', 'coreclkout_hip', 1), ('input', 'slow_clk', 1), ('input', 'sys_reset_n', 1)] + [('input', n, width.get(n) or allw[n]) for n in core_in_k[k]]
                + [('output', n, width.get(n) or allw[n]) for n in core_out_k[k]])

    cnames = [f'{name}_core' if nports == 1 else f'{name}_core_p{k}' for k in range(nports)]
    for k in range(nports):
        p = dict(plist[k])
        if nports > 1:
            p['PORT'] = k
            p['NPORTS'] = nports
        plist[k] = p
        L.append('(* carc_foreign = "rtile_carc::RtileCore", carc_clock = "coreclkout_hip" *)')
        L.append(f'module {cnames[k]}')
        L.append('#(')
        pl = list(p.items())
        for i, (pn, pv) in enumerate(pl):
            L.append(f'  parameter longint {pn} = {pv}' + (',' if i + 1 < len(pl) else ''))
        L.append(')')
        L.append('(')
        cp = core_ports(k)
        for i, (d, n, wd) in enumerate(cp):
            L.append(f'  {decl(d, wd)} {n}' + (',' if i + 1 < len(cp) else ''))
        L += [');', 'endmodule', '']
    L += [f'module {name} (']
    for k, (n, d, _) in enumerate(rows):
        L.append(f'  {decl(d, width[n])} {n}' + (',' if k + 1 < len(rows) else ''))
    L += [');', '', f'  // coreclkout_hip: free-running at {mhz:g} MHz (one clock for every port); slow_clk: divide-by-2 (the guide: 2 or 4)', "  reg clk_r = 1'b0;",
          f'  always #{half} clk_r = ~clk_r;', "  reg slow_r = 1'b0;", '  always @(posedge clk_r) slow_r <= ~slow_r;', '  assign coreclkout_hip = clk_r;', '  assign slow_clk = slow_r;',
          '  assign pin_perst_n_o = pin_perst_n;',
          '  // the engines run once PERST# is released and the device is configured (one PERST# resets every port)', "  wire sys_reset_n = (pin_perst_n === 1'b1) && (ninit_done === 1'b0);", '']
    for n in hidden:
        L.append(f'  wire{" [" + str(allw[n] - 1) + ":0]" if allw[n] > 1 else ""} {n};   // a port of the foreign module this port\'s role does not have (MSI pending ready on Ports 2 / 3, ...): one signature for every port')
    for n in extra_in:
        L.append(f"  wire{' [' + str(allw[n] - 1) + ':0]' if allw[n] > 1 else ''} {n} = {allw[n]}'d0;   // an input of the foreign module this port\'s role does not have: tied 0")
    L.append('')
    for k in range(nports):
        p = plist[k]
        L.append(f'  {cnames[k]} #(')
        pl = list(p.items())
        for i, (pn, pv) in enumerate(pl):
            L.append(f'    .{pn}({pv})' + (',' if i + 1 < len(pl) else ''))
        L.append(f'  ) {"core" if nports == 1 else f"core_p{k}"} (')
        cp = core_ports(k)
        for i, (d, n, wd) in enumerate(cp):
            L.append(f'    .{n}({n})' + (',' if i + 1 < len(cp) else ''))
        L += ['  );', '']
    for n in [r[0] for r in rows if r[0] in t_all]:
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
