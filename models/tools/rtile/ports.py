#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The user-facing port table of Intel's R-tile Avalon-ST IP for PCI Express (EP, port 0), as data (single source of truth).

Transcribed from the public user guide, Intel/Altera document 683501 "R-Tile Avalon Streaming IP for PCI Express User Guide", version
26.1.1 (2026-10-23), section/table cited per row. `gen_ports_md()` renders docs/ref/intel_rtile_ports.md; gen_shell.py and check_ports.py
read the same table. Names are the guide's with X = 0 (the x16 core): `p0_rx_st<N>_data_o`, N = segment. The guide spells the same
signal several ways (`pX_`, `p<n>_`, `_p0/1` for the CII); every spelling that is a choice is flagged I.

Modes: `x8` = one 256-bit segment (x8 single-width), `x16` = two segments (x16 single-width), `x16w` = four segments (x16 double-width;
Gen5 1x16 only offers this one, guide Tbl 49/50). Widths are per segment: data 256, header 128, prefix 32. The bifurcated modes (guide 3.1 Tbl 14,
Tbl 2/3): `2x8` = Ports 0 and 1, each an x8 core in single-width mode (one 256-bit segment), `4x4` = Ports 0..3, each an x4 core in single-width mode
(one 128-bit segment). Every port is its own link with its own configuration space, `p<k>_` ports and checker; double-width bifurcated modes
`2x8w` / `4x4w` (two segments per port, `st1_*` of Tbl 50/51; a TLP may start in segment 1 under the conditions of Tbl 60) are generated. Unlike the P-tile (whose x4 ports are Root
Port only) every R-tile topology is EP / RP / BP (Tbl 2): there is no Root-Port-only mode; the role is the guide's Port Mode parameter, `rtile_port_mode`
(`endpoint`, the default, or `root_port`) of gen_shell.py, one role for every port of an IP. The port set of a Root Port follows the "EP / RP" column of each
table (rows of `EP_ONLY` are absent, rows flagged `rp` present).
"""
import json
import os
import sys

G = '683501 v26.1.1'
MODES = ('x8', 'x16', 'x16w', '2x8', '4x4', '2x8w', '4x4w')
# the width class of each port of a mode; NSEG / lanes per class
BIF = {'x8': ('x8',), 'x16': ('x16',), 'x16w': ('x16w',), '2x8': ('x8', 'x8'), '4x4': ('x4',) * 4,
       '2x8w': ('x8w', 'x8w'), '4x4w': ('x4w',) * 4}
NSEG = {'x8': 1, 'x16': 2, 'x16w': 4, 'x4': 1, 'x8w': 2, 'x4w': 2}
CLS_LANES = {'x8': 8, 'x16': 16, 'x16w': 16, 'x4': 4, 'x8w': 8, 'x4w': 4}
LANES = {'x8': 8, 'x16': 16, 'x16w': 16, '2x8': 16, '4x4': 16, '2x8w': 16, '4x4w': 16}
# double-width bifurcated classes (guide Tbl 50/51: two segments per port; Tbl 60: a TLP may start in segment 1)
DOUBLE_BIF = ('x8w', 'x4w')
# widths of the x4 class that differ from the x8 class (one 128-bit data segment; the empty field has 2 bits [I])
X4_W = {'data_o': 128, 'data_i': 128, 'empty_o': 2, 'data_par_o': 4, 'data_par_i': 4}
# PTM exists on Ports 0 and 1 only (guide 4.3.2)
PTM_PORTS = 2

# rows that exist in Endpoint mode only (the "EP" / "EP/BP" column of Tbl 65 `app_int_*`, Tbl 66 `msi_pnd_*`, Tbl 78 `flr_*`; the CII Tbl 72 and the VF error flags Tbl 16 are
# flagged `cii` / `sr`): absent in Root Port mode. Rows flagged `rp` (`irq_status_o` Tbl 65: RP; `apps_pm_xmt_turnoff_i` Tbl 75: RP; `app_init_rst_i` Tbl 75: RP/BP) exist in it only.
EP_ONLY = {'p0_app_int_i', 'p0_app_int_ready_o', 'p0_msi_pnd_func_i', 'p0_msi_pnd_addr_i', 'p0_msi_pnd_byte_i', 'p0_msi_pnd_ready_o', 'p0_flr_rcvd_pf_o', 'p0_flr_rcvd_vf_o',
           'p0_flr_rcvd_pf_num_o', 'p0_flr_rcvd_vf_num_o', 'p0_flr_completed_pf_i', 'p0_flr_completed_vf_i', 'p0_flr_completed_pf_num_i', 'p0_flr_completed_vf_num_i'}
# the MSI pending interface is on Ports 0 and 1 only ("Only Ports 0 and 1 support MSI", 4.3.4.2)
MSI_PORTS = 2
MSI_PND = {'p0_msi_pnd_func_i', 'p0_msi_pnd_addr_i', 'p0_msi_pnd_byte_i', 'p0_msi_pnd_ready_o'}

# credit counters: header P, NP, CPL then data P, NP, CPL
R = []


def row(name, d, w, grp, src, flag='', note='', modes=MODES):
    """flag: '' as the guide; 'I' the guide leaves a detail open; 'opt' optional interface not generated; 'cii' the Configuration Intercept Interface
    (generated with `cii_enabled`); 'sr' the VF error flag interface (generated for an SR-IOV configuration, Port 0 only); 'rp' a Root Port mode only port."""
    R.append(dict(name=name, dir=d, w=w, group=grp, src=src, flag=flag, note=note, modes=modes))


# ---- clocks and resets (4.1)
S = f'{G} 4.1.1 Tbl 46'
row('coreclkout_hip', 'output', 1, 'clock', S, '', 'Application clock (Gen3/4 250/275/300 MHz, Gen5 400..500 MHz)')
row('slow_clk', 'output', 1, 'clock', S, 'I', 'divide-by-2 of coreclkout_hip in the shell; interrupt, FLR, reconfiguration and status ports are timed by it')
row('refclk0', 'input', 1, 'clock', S, 'I', 'guide: refclk0..2 per controller group; the shell reads none (no PHY)')
row('refclk1', 'input', 1, 'clock', S, 'I', 'as refclk0')
S = f'{G} 4.1.2 Tbl 47'
row('pin_perst_n', 'input', 1, 'reset', S, '', 'PERST# from the board')
row('pin_perst_n_o', 'output', 1, 'reset', S, '', 'PERST# as seen by the fabric (the shell passes it through)')
row('ninit_done', 'input', 1, 'reset', S, '', 'high = FPGA not yet configured')
row('p0_reset_status_n_o', 'output', 1, 'reset', S, '', 'low until PERST# is released and the hard IP is out of reset; sync to coreclkout_hip')
row('p0_slow_reset_status_n_o', 'output', 1, 'reset', S, '', 'the same in the slow_clk domain')
row('p0_cold_perst_n_i', 'input', 1, 'reset', S, '', 'per-controller cold reset; tie 1 when unused (the shell ignores it)')
row('p0_warm_perst_n_i', 'input', 1, 'reset', S, '', 'per-controller warm reset; tie 1 when unused (the shell ignores it)')
row('p0_ip_rst_n_o', 'output', 1, 'reset', S, '', 'hard reset controller status for the controller')
# ---- serial (4.2)
S = f'{G} 4.2'
row('tx_p_out', 'output', 'lanes', 'serial', S)
row('tx_n_out', 'output', 'lanes', 'serial', S)
row('rx_p_in', 'input', 'lanes', 'serial', S)
row('rx_n_in', 'input', 'lanes', 'serial', S)
# ---- Avalon-ST RX (4.3.1.3 Tbl 56): per segment
S = f'{G} 4.3.1.3 Tbl 56'
for sfx, d, w, note in (('data_o', 'output', 256, 'one 256-bit slice per segment'), ('hdr_o', 'output', 128, 'DW0 in bits [127:96] [I: header format option not modelled]'),
                        ('prefix_o', 'output', 32, 'first TLP prefix, big endian; zero if none'), ('sop_o', 'output', 1, ''), ('eop_o', 'output', 1, ''),
                        ('dvalid_o', 'output', 1, 'data valid'), ('hvalid_o', 'output', 1, 'header valid'), ('pvalid_o', 'output', 1, 'prefix valid'),
                        ('empty_o', 'output', 3, 'unused DWs of the eop slot, from the MSB end'), ('bar_o', 'output', 3, 'valid with sop'),
                        ('pfnum_o', 'output', 3, 'valid with sop'), ('vfnum_o', 'output', 11, 'valid with vfactive and sop'), ('vfactive_o', 'output', 1, 'valid with sop')):
    row(f'p0_rx_st<N>_{sfx}', d, w, 'rx', S, '', note)
row('p0_rx_st_ready_i', 'input', 1, 'rx', S, '', 'must be tied high (RX flow control is by credits)')
# ---- Avalon-ST TX (4.3.1.4 Tbl 58)
S = f'{G} 4.3.1.4 Tbl 58'
for sfx, d, w, note in (('data_i', 'input', 256, ''), ('hdr_i', 'input', 128, 'the IP supplies the requester / completer bus and device'), ('prefix_i', 'input', 32, 'big endian; zero if none'),
                        ('sop_i', 'input', 1, 'segments 0 and 2 only'), ('eop_i', 'input', 1, ''), ('dvalid_i', 'input', 1, ''), ('hvalid_i', 'input', 1, ''), ('pvalid_i', 'input', 1, '')):
    row(f'p0_tx_st<N>_{sfx}', d, w, 'tx', S, '', note)
row('p0_tx_st_ready_o', 'output', 1, 'tx', S, '', 'no fixed latency: valid drops within 16 cycles of ready falling')
# ---- credits (4.3.1.2.4 Tbl 54, 4.3.1.2.5 Tbl 55)
S = f'{G} 4.3.1.2.4 Tbl 54'
for k, (wu, wc) in (('h', (3, 6)), ('d', (3, 12))):
    row(f'p0_rx_st_{k}crdt_update_i', 'input', wu, 'credit', S, '', 'application grants credits [0] P [1] NP [2] CPL')
    row(f'p0_rx_st_{k}crdt_update_cnt_i', 'input', wc, 'credit', S, '', 'credits released: 2 bits (header, max 3) or 4 bits (data, max 15) per type')
    row(f'p0_rx_st_{k}crdt_init_i', 'input', wu, 'credit', S, '', 'application: initialisation phase')
    row(f'p0_rx_st_{k}crdt_init_ack_o', 'output', wu, 'credit', S, '', 'IP: ready for the initialisation')
S = f'{G} 4.3.1.2.5 Tbl 55'
for k, (wu, wc) in (('h', (3, 6)), ('d', (3, 12))):
    row(f'p0_tx_st_{k}crdt_update_o', 'output', wu, 'credit', S, '', 'IP reports the link partner\'s credits [0] P [1] NP [2] CPL')
    row(f'p0_tx_st_{k}crdt_update_cnt_o', 'output', wc, 'credit', S, '', 'credits released (header max 3, data max 15)')
    row(f'p0_tx_st_{k}crdt_init_o', 'output', wu, 'credit', S, '', 'IP: initialisation phase')
    row(f'p0_tx_st_{k}crdt_init_ack_i', 'input', wu, 'credit', S, '', 'application: ready for the initialisation')
# ---- interrupts (4.3.4)
S = f'{G} 4.3.4.1 Tbl 65'
row('p0_app_int_i', 'input', 8, 'irq', S, '', 'slow_clk; legacy INTx per PF; hold until app_int_ready_o')
row('p0_app_int_ready_o', 'output', 8, 'irq', S, '', 'slow_clk; one bit per PF')
row('p0_irq_status_o', 'output', 1, 'irq', S, 'rp', 'slow_clk; RP only: legacy interrupts the Root Port receives (the source is logged in the Root Port Interrupt Status registers)')
S = f'{G} 4.3.3 Tbl 64'
for n, note in (('sys_atten_button_pressed_i', 'Attention Button Pressed: sets the Slot Status bit'), ('sys_pwr_fault_det_i', 'Power Fault Detected'),
                ('sys_cmd_cpled_int_i', 'Command Completed Interrupt'), ('sys_pre_det_state_i', 'card present (1) / slot empty (0)'),
                ('sys_mrl_sensor_state_i', 'MRL sensor: 0 closed, 1 open'), ('sys_eml_interlock_engaged_i', 'electromechanical interlock engaged')):
    row('p0_' + n, 'input', 1, 'hotplug', S, 'hp', 'RP only, optional (`hot_plug_enabled`); ' + note)
S = f'{G} 4.3.4.2 Tbl 66'
row('p0_msi_pnd_func_i', 'input', 3, 'irq', S, '', 'slow_clk; Ports 0 and 1 only (EP / BP)')
row('p0_msi_pnd_addr_i', 'input', 2, 'irq', S)
row('p0_msi_pnd_byte_i', 'input', 8, 'irq', S)
row('p0_msi_pnd_ready_o', 'output', 1, 'irq', S)
# ---- Hard IP reconfiguration (4.3.5 Tbl 69)
S = f'{G} 4.3.5 Tbl 69'
row('p0_hip_reconfig_address_i', 'input', 32, 'reconfig', S, '', '[31:21] VF number, [19:17] PF number, [16] VF active, [15:0] register offset')
row('p0_hip_reconfig_read_i', 'input', 1, 'reconfig', S, '', 'not pipelined')
row('p0_hip_reconfig_readdata_o', 'output', 8, 'reconfig', S)
row('p0_hip_reconfig_readdatavalid_o', 'output', 1, 'reconfig', S)
row('p0_hip_reconfig_write_i', 'input', 1, 'reconfig', S, 'I', 'Endpoint: writes are accepted and ignored by the shell; Root Port: the write programs the Root Port\'s own configuration space')
row('p0_hip_reconfig_writedata_i', 'input', 8, 'reconfig', S)
row('p0_hip_reconfig_waitrequest_o', 'output', 1, 'reconfig', S)
# ---- error interface (4.3.6 Tbl 70): `serr_out_o` is EP / RP / BP; the application-driven `app_err_*` are EP / RP (the 'misc' rows below)
S = f'{G} 4.3.6 Tbl 70'
row('p0_serr_out_o', 'output', 1, 'error', S, '', 'slow_clk; EP: asserted when the IP sends an error message; RP: a pulse for an ERR_COR / ERR_NONFATAL / ERR_FATAL (not modelled: tied 0); BP: the Transaction Layer / Data Link Layer errors detected by the IP (a malformed TLP, an ECRC error with Strip ECRC) enabled in TLPBYPASS_ERR_EN')
# ---- status (4.3.10 Tbl 76), FLR (4.3.12 Tbl 78)
S = f'{G} 4.3.9 Tbl 75'
row('p0_apps_pm_xmt_turnoff_i', 'input', 1, 'pm', S, 'rp', 'slow_clk; RP only: pulse requesting a PM_Turn_Off message')
row('p0_app_init_rst_i', 'input', 1, 'pm', S, 'rp', 'asynchronous; RP / TL Bypass: pulse requesting a hot reset of the downstream device')
S = f'{G} 4.3.10 Tbl 76'
row('p0_link_up_o', 'output', 1, 'status', S)
row('p0_dl_up_o', 'output', 1, 'status', S)
row('p0_ltssm_state_delay_o', 'output', 6, 'status', S, '', 'slow_clk; delayed LTSSM state (6\'h11 = S_L0)')
S = f'{G} 4.3.12 Tbl 78'
row('p0_flr_rcvd_pf_o', 'output', 8, 'flr', S, '', 'slow_clk; a pulse')
row('p0_flr_rcvd_vf_o', 'output', 1, 'flr', S)
row('p0_flr_rcvd_pf_num_o', 'output', 3, 'flr', S)
row('p0_flr_rcvd_vf_num_o', 'output', 11, 'flr', S)
row('p0_flr_completed_pf_i', 'input', 8, 'flr', S, '', 'slow_clk; a one-cycle pulse')
row('p0_flr_completed_vf_i', 'input', 1, 'flr', S)
row('p0_flr_completed_pf_num_i', 'input', 3, 'flr', S)
row('p0_flr_completed_vf_num_i', 'input', 11, 'flr', S)
# ---- optional, documented only
S = f'{G} 4.3.8 Tbl 72'
for n, d, w in (('cii_req_o', 'output', 1), ('cii_hdr_poisoned_o', 'output', 1), ('cii_hdr_first_be_o', 'output', 4), ('cii_func_num_o', 'output', 3),
                ('cii_wr_vf_active_o', 'output', 1), ('cii_vf_num_o', 'output', 11), ('cii_wr_o', 'output', 1), ('cii_addr_o', 'output', 10),
                ('cii_dout_o', 'output', 32), ('cii_override_en_i', 'input', 1), ('cii_override_din_i', 'input', 32), ('cii_halt_i', 'input', 1)):
    row('p0_' + n, d, w, 'cii', S, 'cii', 'Configuration Intercept Interface (EP), optional; the guide names the ports pX_cii_* and cii_halt_p0/1 `I`')
for n, d, w in (('rx_st<N>_data_par_o', 'output', 8), ('rx_st<N>_hdr_par_o', 'output', 4), ('rx_st<N>_prefix_par_o', 'output', 1),
                ('tx_st<N>_data_par_i', 'input', 8), ('tx_st<N>_hdr_par_i', 'input', 4), ('tx_st<N>_prefix_par_i', 'input', 1)):
    row('p0_' + n, d, w, 'parity', f'{G} 4.3.1.3 / 4.3.1.4', 'par', 'Enable Parity Ports on Avalon-ST Interface (`parity_enabled`): one XOR bit per 32 bits (4.3.1.1 Tbl 56 / 58)')
S = f'{G} 4.3.2 Tbl 63'
for n, d, w, note in (('ptm_context_valid_o', 'output', 1, 'the value on ptm_local_clock_o is valid (low while a PTM dialogue is in progress)'),
                      ('clk_updated_o', 'output', 1, 'one-cycle pulse: the dialogue completed and the result is on ptm_local_clock_o'),
                      ('ptm_local_clock_o', 'output', 64, 'the master time at t1\' plus the latency to compute and drive it'),
                      ('ptm_manual_update_i', 'input', 1, 'one coreclkout_hip cycle: request a PTM handshake (a snapshot of the latest time)')):
    row('p0_' + n, d, w, 'ptm', S, 'ptm', 'PTM (EP, Ports 0 and 1; Configuration Mode 0 or 1 only), optional (`ptm_enabled`): ' + note)
for n, d, w in (('pm_state_o', 'output', 3), ('pm_dstate_o', 'output', 32), ('apps_pm_xmt_pme_i', 'input', 8), ('app_err_valid_i', 'input', 1),
                ('app_err_info_i', 'input', 13), ('app_err_hdr_i', 'input', 32), ('app_err_func_num_i', 'input', 3)):
    row('p0_' + n, d, w, 'misc', f'{G} 4.3.6 / 4.3.9', 'opt', 'power management / error interface: not modelled')


# ---- VF error flag interface (3.2.1.2.1 Tbl 16, EP, SR-IOV only): one set s0 on the x16 core (the x8 core has s0 and s1: Port 1's second set is a gap)
S = f'{G} 3.2.1.2.1 Tbl 16'
row('p0_vf_err_poisonedwrreq_s0_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Poisoned Write Request was received')
row('p0_vf_err_poisonedcompl_s0_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Poisoned Completion was received')
row('p0_vf_err_ur_posted_s0_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Posted UR request was received')
row('p0_vf_err_ca_postedreq_s0_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Posted CA request was received')
row('p0_vf_err_vf_num_s0_o', 'output', 11, 'vferr', S, 'sr', 'SR-IOV only: the VF with the error')
row('p0_vf_err_func_num_s0_o', 'output', 3, 'vferr', S, 'sr', 'SR-IOV only: the PF of that VF')
row('vf_err_overflow_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: VF error FIFO overflow [I: no p<n>_ prefix in the table: one per IP]')
row('user_sent_vfnonfatalmsg_s0_i', 'input', 1, 'vferr', S, 'sr', 'SR-IOV only: the application sent a non-fatal error message for a VF')
row('user_vfnonfatalmsg_vfnum_s0_i', 'input', 11, 'vferr', S, 'sr', 'SR-IOV only: its VF number')
row('user_vfnonfatalmsg_func_num_s0_i', 'input', 3, 'vferr', S, 'sr', 'SR-IOV only: its PF number')


def seg_names(name, cls):
    """The names `name` stands for in a port of width class `cls` (`<N>` = segment number)."""
    if '<N>' not in name:
        return [name]
    out = []
    for n in range(NSEG[cls]):
        if name.endswith('_sop_i') and n not in ((0, 1) if cls in DOUBLE_BIF else (0, 2)):
            continue
        out.append(name.replace('<N>', str(n)))
    return out


def _width(r, name, cls, mode):
    if r['w'] == 'lanes':
        return LANES[mode]
    if cls in ('x4', 'x4w'):
        for sfx, w in X4_W.items():
            if name.endswith('_' + sfx):
                return w
    return r['w']


# the role of a port: `ep` Endpoint, `rp` Root Port, `up` / `dn` TL Bypass Upstream / Downstream (guide Tbl 2 / 3 / 42; "Port Mode: Native Endpoint / Root Port / Downstream /
# Upstream", 5.1). Table 42 lists the TL Bypass topologies: x16 UP | DN; x8/x8 UP/UP, UP/DN, DN/UP, DN/DN; x4/x4/x4/x4 UP/UP/UP/UP, DN/DN/DN/DN.
ROLES = ('ep', 'rp', 'up', 'dn')
BP_ROLES = ('up', 'dn')
BP_MODES = ('x16', 'x16w', '2x8', '2x8w', '4x4', '4x4w')
# the "EP/RP/BP" column of the guide's tables (Tbl 64, 65, 66, 70, 72, 75, 78, 79, 80, 63; the role words are re-read from the guide text by tools/rtile/test_check_ports.py's
# companion analysis): the rows a TL Bypass port does NOT have are those of EP (`app_int_*`, `flr_*`, CII, VF error flags, PTM), RP (`irq_status_o`, `sys_*`,
# `apps_pm_xmt_turnoff_i`) and EP/RP (`app_err_*`); `msi_pnd_*` are "EP/BP" (Upstream, Table 74: "EP/BP UP"), `app_init_rst_i` "RP/BP" (Downstream: "This port is now exposed when
# the IP is in the TL Bypass Downstream mode", Tbl 75).


def ports(mode, sriov=False, include_opt=False, cii=False, rp=False, hp=False, par=False, ptm=False, roles=None):
    """[(name, dir, width, row)] for `mode`: the shared ports (clocks, reference clocks, PERST, serial lanes, VF error `user_*` inputs) first, then every port's own
    group `p<k>_...` (segment numbers expanded). The VF error flag interface (flag `sr`) only with `sriov` (its `p0_` set on Port 0 only), the CII (flag `cii`)
    with `cii`; optional-interface rows only with include_opt. `rp`: Root Port mode: the EP-only rows, the CII and the VF error flags are absent, the `rp` rows present.
    `roles`: the role of each port (`ep` `rp` `up` `dn`, default every port `rp` / `ep` as `rp` says): TL Bypass ports have neither the EP-only rows nor the Root Port ones."""
    classes = BIF[mode]
    if roles is None:
        roles = ['rp' if rp else 'ep'] * len(classes)

    def keep(r, k):
        f = r['flag']
        role = roles[k]
        if role in BP_ROLES:
            if r['name'] in EP_ONLY:
                return include_opt or (role == 'up' and r['name'] in MSI_PND and k < MSI_PORTS)
            if f in ('cii', 'sr', 'ptm', 'hp', 'opt'):
                return include_opt
            if f == 'rp':
                return include_opt or (role == 'dn' and r['name'] == 'p0_app_init_rst_i')
            if f == 'par':
                return par or include_opt
            return True
        rp = role == 'rp'
        if rp and (r['name'] in EP_ONLY or f in ('cii', 'sr', 'ptm')):
            return include_opt
        if f == 'rp':
            return rp or include_opt
        if not rp and r['name'] in MSI_PND and k >= MSI_PORTS:
            return include_opt
        if f == 'opt':
            return include_opt
        if f == 'cii':
            return cii or include_opt
        if f == 'hp':
            return (rp and hp) or include_opt
        if f == 'par':
            return par or include_opt
        if f == 'ptm':
            return (ptm and not rp and k < PTM_PORTS) or include_opt
        if f == 'sr':
            return (sriov or include_opt) and (k == 0 or not r['name'].startswith('p0_'))
        return True

    out = []
    for r in R:
        if r['name'].startswith('p0_') or not keep(r, 0):
            continue
        out.append((r['name'], r['dir'], _width(r, r['name'], classes[0], mode), r))
    for k, cls in enumerate(classes):
        for r in R:
            n = r['name']
            if not n.startswith('p0_') or not keep(r, k):
                continue
            for nm in seg_names(n, cls):
                out.append((f'p{k}_{nm[3:]}', r['dir'], _width(r, nm, cls, mode), r))
    return out


def gen_ports_md():
    L = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->',
         '# Intel R-tile Avalon-ST IP for PCI Express: user-facing ports (EP)', '',
         'GENERATED by `tools/rtile/ports.py --md`; do not edit. Source of truth for the port-exact shell (`tools/rtile/gen_shell.py`) and its',
         're-check (`tools/rtile/check_ports.py`).', '',
         '**Source document**: Intel/Altera 683501, "R-Tile Avalon Streaming IP for PCI Express User Guide", version 26.1.1, dated 2026-10-23, read',
         'as the HTML topics of https://docs.altera.com/r/docs/683501/ (no PDF obtainable); local copy',
         '`/mnt/ssd/carc-models-specs/intel-pcie/rtile-683501-26.1.1.txt`. Names and widths are the guide\'s, **not** read back from a generated IP;',
         'every row whose spelling or width is a choice carries `I`. Rules: `docs/ref/intel_rtile_rules.md`. Differences from the P-tile (`intel_ptile_ports.md`):',
         '(1) up to four segments, each with separate `hvalid`/`dvalid`/`pvalid`; (2) `rx_st_ready_i` tied high, RX flow control by the credit',
         'handshake the application drives; (3) TX credits are an init/ack/update handshake, not a cumulative limit bus; (4) **no `tl_cfg` bus**: the',
         'configuration is read through the Hard IP reconfiguration interface (Avalon-MM, 8-bit) or the Configuration Intercept Interface;',
         '(5) interrupt, FLR, reconfiguration and status ports run on `slow_clk`; (6) the endpoint IDs are inserted by the IP.', '',
         '## Modes', '',
         '`x8`: one segment (256-bit data), 8 lanes. `x16`: two segments (512-bit), 16 lanes. `x16w`: four segments (1024-bit), 16 lanes. `<N>` is the segment',
         'number; `tx_st<N>_sop_i` exists for segments 0 and 2 only (guide 4.3.1.4). The table is the **Port 0 endpoint** of the three single-port modes; the',
         'bifurcated modes `2x8` and `4x4` (section "Port bifurcation" below) repeat every `p0_` row per port as `p<k>_`.', '',
         '| port | dir | x8 | x16 | x16w | group | source | note |', '|---|---|---|---|---|---|---|---|']
    single = ('x8', 'x16', 'x16w')
    for r in R:
        if r['flag'] in ('opt', 'cii', 'sr', 'rp', 'hp', 'par', 'ptm'):
            continue
        w = [r['w'] if r['w'] != 'lanes' else LANES[m] for m in single]
        cnt = [len(seg_names(r['name'], m)) for m in single]
        cell = lambda i: str(w[i]) if cnt[i] == 1 else f'{w[i]} x {cnt[i]}'
        L.append(f"| `{r['name']}` | {r['dir']} | {cell(0)} | {cell(1)} | {cell(2)} | {r['group']} | {r['src']} | {('**I** ' if r['flag'] == 'I' else '') + r['note']} |")
    L += ['', '## Port bifurcation (guide 3.1 Tbl 14, 4.1, 4.3.1 Tbl 50 / 51)', '',
          'Modes (`rtile_mode`): `2x8` (Ports 0 and 1: two x8 cores, single-width: one 256-bit segment each) and `4x4` (Ports 0..3: four x4 cores, single-width:',
          'one **128-bit** data segment each; the `empty` field has 2 bits **I**). Every R-tile topology is EP / RP / BP (Tbl 2, 3): there is no Root-Port-only port',
          'to treat differently; the role of the IP is `rtile_port_mode` (one role for every port; "Root Port mode" below). The MSI pending interface (`msi_pnd_*`) exists on Ports 0 and 1',
          'only ("Only Ports 0 and 1 support MSI", 4.3.4.2): Ports 2 and 3 of a `4x4` IP have no such ports. Shared ports: `coreclkout_hip`, `slow_clk`, `refclk0/1`, `pin_perst_n`, `pin_perst_n_o`,',
          '`ninit_done`, the serial lanes (16 in both modes: the lane map of Tbl 14 is not modelled, the lanes are not read) and the SR-IOV `vf_err_overflow_o` / `user_*`',
          'inputs. Per port `p<k>_`: every `p0_` row of the table above. SR-IOV (guide 3.2.1): Ports 0 and 1 only (Ports 2 and 3 have one PF); independent per-port',
          'warm resets (`p<n>_cold_perst_n_i`, `p<n>_warm_perst_n_i`) are accepted and ignored: one PERST# resets every port. Double-width bifurcated modes `2x8w` (two x8 cores, two 256-bit segments each) and `4x4w` (four x4 cores, two 128-bit segments each): `tx_st1_sop_i` exists, and a TLP may start in segment 1 only as Tbl 60 allows (segment 0 ends a TLP with data and the new TLP has data: rule RT-FR-11).', '',
          '| mode | ports | width classes | serial lanes | ports in the generated shell |', '|---|---|---|---|---|']
    for m in MODES:
        L.append(f"| `{m}` | {len(BIF[m])} | {', '.join(BIF[m])} | {LANES[m]} | {len(ports(m))} |")
    L += ['', '## Root Port mode (`"rtile_port_mode": "root_port"`; guide 3.1 Tbl 2: every topology is EP / RP / BP)', '',
          'The user\'s logic is the root port, the model is the device behind it. The port set follows the "EP / RP" column of each table of chapter 4: **absent** (EP only):',
          '`app_int_i`, `app_int_ready_o`, `msi_pnd_*`, all `flr_*`, the CII and the VF error flags (a Root Port has one PF, no SR-IOV: 3.2.1, Tbl 15); **present** (RP only):',
          '`irq_status_o`, `apps_pm_xmt_turnoff_i`, `app_init_rst_i` (below). The Hard IP reconfiguration interface is always enabled in Root Port mode and is how the application',
          'reaches the Root Port\'s own configuration space (4.3.5; `hip_reconfig_write_i` / `_writedata_i` are read). The requester / completer ID field of `tx_st<N>_hdr_i[95:80]` is 0 and the IP',
          'translates it to the port\'s B:D.F (00:00.0 .. 00:03.0, 4.3.1.4). Hot plug (`sys_*`, 4.3.3 Tbl 64, `hot_plug_enabled`) is generated: the Slot Status events, the interrupt on `irq_status_o`; `irq_status_o` is driven (hot plug, AER root errors, legacy interrupts of the device). Rules RT-RP-01..03, RT-RC-04, RT-HP-01, RT-AE-01.', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'rp':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w']} | {r['src']} | {r['note']} |")
    L += ['', ' '.join(f'{len(ports(m, rp=True))} ports in {m} Root Port mode,' for m in MODES).rstrip(',') + '.']
    L += ['', '## TL Bypass (`"rtile_port_mode": "tl_bypass_upstream"` / `"tl_bypass_downstream"`; guide 3.3, Tbl 42, Appendix D)', '',
          'The IP does not process the TLPs it receives: it forwards them (Configuration TLPs included) to the application, which implements the Transaction Layer ("the R-Tile Avalon-ST IP does not process',
          'received TLPs internally but outputs them to the user application (this includes the processing of Configuration TLPs, which are forwarded to the application logic)", 3.3.1); what the application',
          'sends is "sent out as-is, without any tracking for completion" (3.3.4.2). The same Avalon-ST interfaces, credit handshakes and Hard IP reconfiguration interface (the "Lite PCIe Configuration Space")',
          'are used. Supported topologies (Tbl 42, `UP` upstream port, `DN` downstream port): x16: UP or DN; x8/x8: UP/UP, UP/DN, DN/UP, DN/DN (**the only mixed roles**); x4/x4/x4/x4: UP/UP/UP/UP or DN/DN/DN/DN.',
          'The Port Mode is a parameter of the IP in the guide (5.1: "Port Mode: Native Endpoint / Root Port / Downstream / Upstream: Specifies the port type"); the generator takes it per port in a TL Bypass IP',
          '(`port<k>_rtile_port_mode`), one role for every port in every other mode. Port set = the guide\'s "EP/RP/BP" column: **absent** in both TL Bypass roles: `app_int_i`, `app_int_ready_o` (EP), `flr_*` (EP), the CII (EP),',
          'the VF error flags (EP), PTM (EP), `app_err_*` (EP/RP), `irq_status_o`, `sys_*`, `apps_pm_xmt_turnoff_i` (RP); Upstream (Tbl 74 "EP/BP UP"): `msi_pnd_*` (Ports 0 and 1) present; Downstream ("RP/BP DN"):',
          '`app_init_rst_i` present ("This port is now exposed when the IP is in the TL Bypass Downstream mode", Tbl 75). `hip_reconfig_write_i` / `_writedata_i` are read (the application writes the',
          'capability registers back into the Lite space, Tbl 45).', '',
          '| mode | Upstream port | Downstream port |', '|---|---|---|']
    for m in BP_MODES:
        L.append(f"| `{m}` | {len(ports(m, roles=['up'] * len(BIF[m])))} ports | {len(ports(m, roles=['dn'] * len(BIF[m])))} ports |")
    L += ['', 'x8/x8 mixed (`2x8`): UP/DN {} ports, DN/UP {} ports.'.format(len(ports('2x8', roles=['up', 'dn'])), len(ports('2x8', roles=['dn', 'up']))), '']
    L += ['', '## SR-IOV ports (generated when the configuration enables SR-IOV: `"vf_count_pf<n>"` > 0)', '',
          'The VF error flag interface (guide 3.2.1.2.1 Tbl 16). Tied 0 / not read by the shell (no VF error is generated: `[I]` the shell has no poisoned or aborted',
          'VF request path); the application may still use `p0_flr_*_vf*` (always present), `rx_st<N>_vf*` and the `tx_st<N>_hdr_i` VF fields.', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'sr':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w']} | {r['src']} | {r['note']} |")
    L += ['', '## Optional interfaces', '', 'The Configuration Intercept Interface (`cii_enabled`) is generated; the others are documented only (not generated).', '',
          '| port | dir | width | source | generated |', '|---|---|---|---|---|']
    for r in R:
        if r['flag'] in ('opt', 'cii', 'hp', 'par', 'ptm'):
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w']} | {r['src']} | {'with `cii_enabled`' if r['flag'] == 'cii' else 'with `hot_plug_enabled` (Root Port)' if r['flag'] == 'hp' else 'with `parity_enabled`' if r['flag'] == 'par' else 'with `ptm_enabled` (EP, Ports 0 and 1)' if r['flag'] == 'ptm' else 'no'} |")
    L += ['', ' '.join(f'{len(ports(m))} default ports in {m} mode,' for m in MODES).rstrip(',') + f'; SR-IOV adds {len(ports("x8", True)) - len(ports("x8"))}, the CII {len(ports("x8", False, False, True)) - len(ports("x8"))} per port.', '',
          '## Formats and handshakes (guide 4.3.1)', '',
          '* Per segment: header 128 bits (**DW0 in bits [127:96]** `I`: the guide\'s "PCIe Header format" option, Fig. 27/28, is a bitmap; this is the P-tile layout),',
          '  data 256 bits (first byte of a DW in the least significant byte), prefix 32 bits (Fmt [31:29], Type [28:24]).',
          '* A TLP with data is qualified by `dvalid`, a TLP without data by `hvalid`; `hvalid | dvalid` is the P-tile-compatible valid (4.3.1.1). `dvalid` may',
          '  deassert between `sop` and `eop` on RX. Segments are processed in index order, a TLP continues in the next segment, then segment 0 of the next cycle.',
          '* RX: up to three `sop` per cycle (Tbl 57); starts in any segment. TX: `sop` only in segments 0 and 2 (also 1 in the double-width bifurcated modes, Tbl 60); `tx_st_ready_o` has no fixed latency: the',
          '  application drops valid within 16 cycles of ready falling (4.3.1.4); no idle cycle between `sop` and `eop` while ready is high.',
          '* Credits (4.3.1.2): per counter (PH NPH CPLH PD NPD CPLD) the sink asserts `init`, the source answers with `init_ack`, the sink sends `update` cycles whose',
          '  `cnt` is added to the source\'s counter (header <= 3, data <= 15 per cycle), `init` falls at least 2 cycles after the last `update`; infinite = one',
          '  `update` with count 0. A data credit is 16 bytes; a header credit covers header, prefix and digest.', '']
    return '\n'.join(L) + '\n'


def ports_json():
    ent = lambda m, *a: [{'name': n, 'dir': d, 'width': w, 'group': r['group'], 'src': r['src'], 'flag': r['flag']} for n, d, w, r in ports(m, *a)]
    return {'doc': '683501', 'version': '26.1.1', 'modes': {m: ent(m, True, True, True) for m in MODES}, 'root_port_modes': {m: ent(m, False, False, False, True) for m in MODES},
            'tl_bypass_upstream': {m: ent(m, False, False, False, False, False, False, False, ['up'] * len(BIF[m])) for m in BP_MODES},
            'tl_bypass_downstream': {m: ent(m, False, False, False, False, False, False, False, ['dn'] * len(BIF[m])) for m in BP_MODES}}


if __name__ == '__main__':
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
    if '--md' in sys.argv:
        open(os.path.join(root, 'docs', 'ref', 'intel_rtile_ports.md'), 'w').write(gen_ports_md())
    if '--json' in sys.argv:
        json.dump(ports_json(), open(os.path.join(root, 'docs', 'ref', 'intel_rtile_ports.json'), 'w'), indent=1)
    if '--check' in sys.argv:
        md = open(os.path.join(root, 'docs', 'ref', 'intel_rtile_ports.md')).read()
        if md != gen_ports_md():
            raise SystemExit('intel_rtile_ports.md is stale: run tools/rtile/ports.py --md')
    print('ports: ' + ' '.join(f'{m} {len(ports(m))} (+{len(ports(m, True, True, True)) - len(ports(m))} optional)' for m in MODES))
