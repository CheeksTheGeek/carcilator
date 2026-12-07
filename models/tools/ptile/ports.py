#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The user-facing port table of Intel's P-tile Avalon-ST IP for PCI Express, as data (single source of truth).

Everything here is transcribed from the public user guide, Intel/Altera document 683059 "P-Tile Avalon Streaming IP for PCI
Express User Guide", version 26.1.1 (2026-10-07), section/table cited per row (SRC). `gen_ports_md()` renders
docs/ref/intel_ptile_ports.md, `ports_json()` the JSON the shell generator and the port re-check read. Names are the guide's:
the guide's bifurcation prefix p0_ is applied to the per-port interfaces (guide 4.1: "p0 : x16 core"); clocks, refclk, pin_perst_n
and ninit_done are shared (no prefix). The guide is inconsistent in places (reset_status_n with and without `_o`, `p#_`, `pn_`,
`p<n>_` spellings, Fig. 14 vs the tables); every name or width that is a choice is flagged I (guide leaves it open).

Modes: `x16` = Gen3/Gen4 x16 EP, 1x16 configuration (two 256-bit segments, 512-bit data), `x8` = 1x8 EP configuration on the x16 core
(one 256-bit segment). Widths are (x16, x8).
"""
import json
import os
import sys

G = '683059 v26.1.1'
# Modes: `x16` (1x16), `x8` (1x8 on the x16 core), `2x8` (two x8 endpoints: Configuration Mode 1, EP / BP only), `4x4` (four x4 ports: Configuration Mode 2,
# "RP/BP": ROOT PORT only, guide Tbl 10; the shell instantiates them as Root Ports with the device behind them). BIF = the width class of each port, ROLE = the
# role of its ports. Widths of a row are (x16, x8); the x4 class derives from the x8 widths except X4_W.
MODES = ('x16', 'x8', '2x8', '4x4')
BIF = {'x16': ('x16',), 'x8': ('x8',), '2x8': ('x8', 'x8'), '4x4': ('x4',) * 4}
ROLE = {'x16': 'ep', 'x8': 'ep', '2x8': 'ep', '4x4': 'rp'}
# rows that exist in Endpoint mode only (guide: the "EP" column of Tbl 62 interrupts, 4.9 MSI pending, 4.4 Tbl 58 10-bit tags, 4.2.2.2 FLR) and in Root Port mode only
EP_ONLY = {'p0_app_int_i', 'p0_10bits_tag_req_en_o', 'p0_msi_pnd_func_i', 'p0_msi_pnd_addr_i', 'p0_msi_pnd_byte_i', 'p0_flr_rcvd_pf_o', 'p0_flr_rcvd_vf_o',
           'p0_flr_rcvd_pf_num_o', 'p0_flr_rcvd_vf_num_o', 'p0_flr_completed_pf_i', 'p0_flr_completed_vf_i', 'p0_flr_completed_pf_num_i', 'p0_flr_completed_vf_num_i'}
RP_ONLY = {'p0_int_status_o', 'p0_apps_pm_xmt_turnoff_i', 'p0_app_init_rst_i'}
LANES = {'x16': 16, 'x8': 8, '2x8': 16, '4x4': 16}
X4_W = {'p0_rx_st_data_o': 128, 'p0_tx_st_data_i': 128, 'p0_rx_st_empty_o': 2, 'p0_rx_st_data_par_o': 16, 'p0_tx_st_data_par_i': 16}
# Port Mode (guide 5.1 "Port Mode: Root Port / Native Endpoint", Tbl 10): the roles a mode may have. x16 (Configuration Mode 0) is EP/RP/BP, 2x8 (Mode 1) EP/BP, 4x4 (Mode 2) RP/BP,
# 1x8 (Mode 3) EP; the Port Mode is one parameter of the IP (every port of the IP has it) except in TLP Bypass, which is not modelled
ROLES = {'x16': ('ep', 'rp'), 'x8': ('ep',), '2x8': ('ep',), '4x4': ('rp',)}
# TLP Bypass (guide 3.3, Tbl 41; "UP = upstream port; DN = downstream port"): X16: UP | DN; X8 (the x8x8 IP): UP/UP, UP/DN, EP*/UP, UP/EP*, DN/DN; X4: UP/UP/UP/UP, DN/DN/DN/DN.
# "(*) TLP Bypass is not enabled in Endpoint mode": the Endpoint port of EP/UP and UP/EP is not modelled (gen_shell.py refuses it, see ptile-shell.md PS13).
BP_ROLES = ('up', 'dn')
# Tbl 41 x8: UP/UP, UP/DN, EP*/UP, UP/EP*, DN/DN ("(*) TLP Bypass is not enabled in Endpoint mode": that port is an ordinary Endpoint, Tbl 85 "TLP Bypass Off : Endpoint")
BP_TOPOLOGIES = {'x16': (('up',), ('dn',)), '2x8': (('up', 'up'), ('up', 'dn'), ('ep', 'up'), ('up', 'ep'), ('dn', 'dn')), '4x4': (('up',) * 4, ('dn',) * 4)}
# rows a TLP Bypass port does not have: "EP", "RP" and "EP/RP" rows of the tables (the error interface's app_err_*, the completion timeout interface: "EP/RP"; the EP-only rows are EP_ONLY,
# the Root Port rows RP_ONLY); `app_init_rst_i` is "RP/BP" (Downstream), `rx_st_tlp_abort_o` "bypass mode only" (both)
NOT_BP = {'p0_app_err_valid_i', 'p0_app_err_hdr_i', 'p0_app_err_info_i', 'p0_app_err_func_num_i', 'p0_cpl_timeout_o', 'p0_cpl_timeout_avmm_clk_i', 'p0_cpl_timeout_avmm_read_i',
          'p0_cpl_timeout_avmm_readdata_o', 'p0_cpl_timeout_avmm_readdata_valid_o', 'p0_cpl_timeout_avmm_write_i', 'p0_cpl_timeout_avmm_writedata_i', 'p0_cpl_timeout_avmm_addr_i',
          'p0_cpl_timeout_avmm_waitrequest_o'}

# (name, dir, (w_x16, w_x8), group, source, flag, note)   flag: '' = as the guide; 'I' = the guide leaves a detail open;
# 'opt' = optional interface not in the shell's default port set (documented, not generated)
R = []

# Optional interface groups the shell can generate (`gen_shell.py` options `rx_abort_ports`, `byte_parity_ports`): the rows of each group
OPT_GROUPS = {
    'abort': ('p0_rx_st_tlp_abort_o',),
    'parity': ('p0_rx_st_data_par_o', 'p0_rx_st_hdr_par_o', 'p0_rx_st_tlp_prfx_par_o', 'p0_rx_par_err_o',
               'p0_tx_st_data_par_i', 'p0_tx_st_hdr_par_i', 'p0_tx_st_tlp_prfx_par_i', 'p0_tx_par_err_o'),
}
# a byte-parity output and the bus it is the parity of (one bit per byte)
PARITY_OF = {'p0_rx_st_data_par_o': 'p0_rx_st_data_o', 'p0_rx_st_hdr_par_o': 'p0_rx_st_hdr_o', 'p0_rx_st_tlp_prfx_par_o': 'p0_rx_st_tlp_prfx_o'}


def row(name, d, w, grp, src, flag='', note=''):
    w = (w, w) if isinstance(w, int) else w
    R.append(dict(name=name, dir=d, w=w, group=grp, src=src, flag=flag, note=note))


# ---- clocks and resets (4.2)
S = f'{G} 4.2.1 Tbl 47'
row('coreclkout_hip', 'output', 1, 'clock', S, '', 'Application clock; Gen3 250 MHz; Gen4 175..500 MHz (Tbl 45/47)')
row('refclk', 'input', 2, 'clock', S, 'I', 'guide: refclk[1:0], 100 MHz +-300 ppm, free running; the shell reads none (no PHY)')
S = f'{G} 4.2.2.1 Tbl 48'
row('pin_perst_n', 'input', 1, 'reset', S, '', 'PERST# (async, active low)')
row('p0_pin_perst_n', 'output', 1, 'reset', S, 'I', 'guide Tbl 48 lists p<n>_pin_perst_n as an output derived from pin_perst_n')
row('p0_reset_status_n', 'output', 1, 'reset', S, 'I',
    'guide Tbl 48 names it p<n>_reset_status_n; Fig. 14 shows reset_status_n; R-tile says pX_reset_status_n_o. Low until PERST# is released and the HIP is out of reset; sync to coreclkout_hip')
row('ninit_done', 'input', 1, 'reset', S, '', 'high = FPGA not yet configured (Reset Release IP output)')
# ---- serial (4.3 Tbl 50)
S = f'{G} 4.3 Tbl 50'
row('tx_p_out', 'output', (16, 8), 'serial', S, '', 'b = lanes (Tbl 46)')
row('tx_n_out', 'output', (16, 8), 'serial', S)
row('rx_p_in', 'input', (16, 8), 'serial', S)
row('rx_n_in', 'input', (16, 8), 'serial', S)
# ---- Avalon-ST RX (4.4.2 Tbl 52); widths 4.4 Tbl 51, Tbl 46
S = f'{G} 4.4.2 Tbl 52'
row('p0_rx_st_data_o', 'output', (512, 256), 'rx', S, '', 'x16: two 256-bit segments [511:256], [255:0]')
row('p0_rx_st_hdr_o', 'output', (256, 128), 'rx', S, '', 'x16: two 128-bit segments; DW0 at the segment MSB end (4.4.1)')
row('p0_rx_st_tlp_prfx_o', 'output', (64, 32), 'rx', S, '', 'first TLP prefix per segment, big endian; all zero if none')
row('p0_rx_st_sop_o', 'output', (2, 1), 'rx', S)
row('p0_rx_st_eop_o', 'output', (2, 1), 'rx', S)
row('p0_rx_st_valid_o', 'output', (2, 1), 'rx', S)
row('p0_rx_st_empty_o', 'output', (6, 3), 'rx', S, '', 'DWs ignored per segment counted from the MSB end; valid only with eop')
row('p0_rx_st_ready_i', 'input', 1, 'rx', S, '', 'readyLatency = readyAllowance = 27 (4.4.3)')
row('p0_rx_st_bar_range_o', 'output', (6, 3), 'rx', S, '', 'EP; 000..101 mem BAR0..5, 110 I/O, 111 expansion ROM; with sop&valid')
row('p0_rx_st_func_num_o', 'output', (6, 3), 'rx', S, '', 'EP; target PF number, with sop')
row('p0_rx_st_vf_active_o', 'output', (2, 1), 'rx', S, '', 'EP; targets a VF; with sop')
row('p0_rx_st_vf_num_o', 'output', (22, 11), 'rx', S, '', 'EP; with vf_active & sop')
row('p0_rx_st_tlp_abort_o', 'output', (2, 1), 'rx', S, 'opt', 'bypass mode only (ECRC error); optional group `abort`')
row('p0_rx_st_data_par_o', 'output', (64, 32), 'rx', S, 'opt', 'only with Enable Byte Parity Ports; optional group `parity`')
row('p0_rx_st_hdr_par_o', 'output', (32, 16), 'rx', S, 'opt', 'parity option')
row('p0_rx_st_tlp_prfx_par_o', 'output', (8, 4), 'rx', S, 'opt', 'parity option')
row('p0_rx_par_err_o', 'output', 1, 'rx', S, 'opt', 'parity option')
# ---- RX flow control (4.4.4 Tbl 55)
S = f'{G} 4.4.4 Tbl 55'
row('p0_rx_buffer_limit_i', 'input', 12, 'credit', S, '', 'optional interface (disabled by default: infinite application RX buffer); in TLPs')
row('p0_rx_buffer_limit_tdm_idx_i', 'input', 2, 'credit', S, '', '00 P, 01 NP, 10 CPL, 11 reserved')
# ---- Avalon-ST TX (4.4.5 Tbl 56)
S = f'{G} 4.4.5 Tbl 56'
row('p0_tx_st_data_i', 'input', (512, 256), 'tx', S)
row('p0_tx_st_hdr_i', 'input', (256, 128), 'tx', S, '', 'hdr[95:84] vf_num, [83] vf_active, [82:80] func_num replace the requester/completer ID')
row('p0_tx_st_tlp_prfx_i', 'input', (64, 32), 'tx', S)
row('p0_tx_st_sop_i', 'input', (2, 1), 'tx', S)
row('p0_tx_st_eop_i', 'input', (2, 1), 'tx', S)
row('p0_tx_st_valid_i', 'input', (2, 1), 'tx', S)
row('p0_tx_st_ready_o', 'output', 1, 'tx', S, '', 'readyLatency = readyAllowance = 3 (4.4.5, 4.4.6)')
row('p0_tx_st_err_i', 'input', (2, 1), 'tx', S, '', 'with eop: nullify the packet')
row('p0_tx_st_data_par_i', 'input', (64, 32), 'tx', S, 'opt', 'parity option (group `parity`): the application provides the parity of every byte of tx_st_data_i')
row('p0_tx_st_hdr_par_i', 'input', (32, 16), 'tx', S, 'opt', 'parity option')
row('p0_tx_st_tlp_prfx_par_i', 'input', (8, 4), 'tx', S, 'opt', 'parity option')
row('p0_tx_par_err_o', 'output', 1, 'tx', S, 'opt', 'parity option: a parity error during TX TLP transmission (the IP transmits the TLP anyway)')
# ---- TX flow control (4.4.7 Tbl 57)
S = f'{G} 4.4.7 Tbl 57'
row('p0_tx_cdts_limit_o', 'output', 16, 'credit', S, '', 'cumulative link-partner credit limit, rolls over; header types use the low 12 bits')
row('p0_tx_cdts_limit_tdm_idx_o', 'output', 3, 'credit', S, '', '000 PH 001 NPH 010 CPLH 011 rsv 100 PD 101 NPD 110 CPLD 111 rsv')
# ---- tags (4.4.8 Tbl 58)
row('p0_10bits_tag_req_en_o', 'output', 8, 'tag', f'{G} 4.4.8 Tbl 58', '', 'per PF; x16 core only (always-on 10-bit tags on Port 0); the shell drives bit 0 from Device Control 2 bit 12 of PF0')
# ---- hard IP status (4.5 Tbl 61)
S = f'{G} 4.5 Tbl 61'
row('p0_link_up_o', 'output', 1, 'status', S)
row('p0_dl_up_o', 'output', 1, 'status', S)
row('p0_ltssm_state_o', 'output', 6, 'status', S, '', '6\'h11 = S_L0 (encoding in Tbl 61)')
row('p0_surprise_down_err_o', 'output', 1, 'status', S, 'I', 'guide: surprise_down_err_o, asynchronous')
# ---- interrupts (4.6)
row('p0_app_int_i', 'input', 8, 'irq', f'{G} 4.6.1 Tbl 62', '', 'EP; one INTx per PF; hold >= 8 cycles; high->low = Deassert_INTx')
row('p0_int_status_o', 'output', 1, 'irq', f'{G} 4.6.1 Tbl 62', 'rp', 'RP only: legacy interrupts the Root Port receives (the source is logged in the Root Port Interrupt Status registers)')
S = f'{G} 4.6.2 Tbl 63'
row('p0_msi_pnd_func_i', 'input', 3, 'irq', S)
row('p0_msi_pnd_addr_i', 'input', 2, 'irq', S)
row('p0_msi_pnd_byte_i', 'input', 8, 'irq', S)
# ---- error (4.7 Tbl 67, 68)
S = f'{G} 4.7 Tbl 67'
row('p0_serr_out_o', 'output', 1, 'error', S)
row('p0_hip_enter_err_mode_o', 'output', 1, 'error', S)
row('p0_app_err_valid_i', 'input', 1, 'error', S)
row('p0_app_err_hdr_i', 'input', 32, 'error', S, '', 'header+prefix over five cycles')
row('p0_app_err_info_i', 'input', 13, 'error', S, '', 'bit map in Tbl 67')
row('p0_app_err_func_num_i', 'input', 3, 'error', S)
S = f'{G} 4.7.1 Tbl 68'
row('p0_cpl_timeout_o', 'output', 1, 'error', S)
row('p0_cpl_timeout_avmm_clk_i', 'input', 1, 'error', S)
row('p0_cpl_timeout_avmm_read_i', 'input', 1, 'error', S)
row('p0_cpl_timeout_avmm_readdata_o', 'output', 8, 'error', S)
row('p0_cpl_timeout_avmm_readdata_valid_o', 'output', 1, 'error', S)
row('p0_cpl_timeout_avmm_write_i', 'input', 1, 'error', S)
row('p0_cpl_timeout_avmm_writedata_i', 'input', 8, 'error', S)
row('p0_cpl_timeout_avmm_addr_i', 'input', 21, 'error', S)
row('p0_cpl_timeout_avmm_waitrequest_o', 'output', 1, 'error', S)
# ---- power management (4.9 Tbl 72)
S = f'{G} 4.9 Tbl 72'
row('p0_pm_state_o', 'output', 3, 'pm', S, '', '000 L0/IDLE 001 L0s 010 L1 011 L2 100 L3')
row('p0_pm_dstate_o', 'output', 32, 'pm', S, '', 'four one-hot bits per PF: 0001 D0, 0010 D1, 0100 D2, 1000 D3')
row('p0_apps_pm_xmt_pme_i', 'input', 8, 'pm', S)
row('p0_app_ready_entr_l23_i', 'input', 1, 'pm', S)
row('p0_apps_pm_xmt_turnoff_i', 'input', 1, 'pm', S, 'rp', 'RP only: PME_Turn_Off message request')
row('p0_app_init_rst_i', 'input', 1, 'pm', S, 'rp', 'RP / TLP Bypass only: initiate a hot reset')
row('p0_app_req_retry_en_i', 'input', 8, 'pm', S, '', 'one bit per PF')
row('p0_sys_aux_pwr_det_i', 'input', 1, 'pm', S, 'I', 'guide: p#_sys_aux_pwr_det_i; tie 0 (no L2)')
row('p0_app_xfer_pending_i', 'input', 1, 'pm', S)
# ---- hot plug (4.8 Tbl 70, RP only, available when the Slot Status register of the PCI Express capability is enabled: `hot_plug_enabled`)
S = f'{G} 4.8 Tbl 70'
for n, d_ in (('sys_atten_button_pressed_i', 'sets the Attention Button Pressed bit in the Slot Status register'), ('sys_pwr_fault_det_i', 'the power controller detected a power fault: Power Fault Detected'),
              ('sys_mrl_sensor_chged_i', 'the state of the MRL sensor has changed: MRL Sensor Changed'), ('sys_pre_det_chged_i', 'the state of the card presence detector has changed: Presence Detect Changed'),
              ('sys_cmd_cpled_int_i', 'the Hot Plug controller completed a command: Command Completed'), ('sys_pre_det_state_i', 'a card is present in the slot (1) or not (0): Presence Detect State'),
              ('sys_mrl_sensor_state_i', 'MRL Sensor State: 0 closed, 1 open'), ('sys_eml_interlock_engaged_i', 'electromechanical interlock engaged: its status bit in the Slot Status register')):
    row('p0_' + n, 'input', 1, 'hotplug', S, 'hp', 'RP only, optional (hot plug): ' + d_)
# ---- configuration output (4.10 Tbl 73-75)
S = f'{G} 4.10 Tbl 73'
row('p0_tl_cfg_ctl_o', 'output', 16, 'cfg', S, '', 'TDM: value selected by tl_cfg_add_o (Tbl 74)')
row('p0_tl_cfg_add_o', 'output', 5, 'cfg', S)
row('p0_tl_cfg_func_o', 'output', 3, 'cfg', S)
row('p0_dl_timer_update_o', 'output', 1, 'cfg', f'{G} 4.10 Tbl 75')
# ---- FLR (4.2.2.2 Tbl 49)
S = f'{G} 4.2.2.2 Tbl 49'
row('p0_flr_rcvd_pf_o', 'output', 8, 'flr', S, '', 'stays high until flr_completed_pf_i; 100 ms limit')
row('p0_flr_rcvd_vf_o', 'output', 1, 'flr', S)
row('p0_flr_rcvd_pf_num_o', 'output', 3, 'flr', S)
row('p0_flr_rcvd_vf_num_o', 'output', 11, 'flr', S)
row('p0_flr_completed_pf_i', 'input', 8, 'flr', S)
row('p0_flr_completed_vf_i', 'input', 1, 'flr', S)
row('p0_flr_completed_pf_num_i', 'input', 3, 'flr', S)
row('p0_flr_completed_vf_num_i', 'input', 11, 'flr', S)
# ---- VF error flag interface (3.2.1.2.1 Tbl 14, EP, SR-IOV only): 4 sets s0..s3 on the x16 core (in 1x8 mode only the Port 0 signals are active)
S = f'{G} 3.2.1.2.1 Tbl 14'
for k in range(4):
    row(f'p0_vf_err_poisonedwrreq_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Poisoned Write Request was received (set s%d)' % k)
    row(f'p0_vf_err_poisonedcompl_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Poisoned Completion was received')
    row(f'p0_vf_err_ur_posted_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Posted UR request was received')
    row(f'p0_vf_err_ca_postedreq_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Posted CA request was received [I: Tbl 14 spells it ca_postedreq, the top-level figure ca_posted]')
    row(f'p0_vf_err_vf_num_s{k}_o', 'output', 11, 'vferr', S, 'sr', 'SR-IOV only: the VF with the error')
    row(f'p0_vf_err_func_num_s{k}_o', 'output', 3, 'vferr', S, 'sr', 'SR-IOV only: the PF of that VF')
row('vf_err_overflow_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: VF error FIFO overflow [I: the table gives no p<n>_ prefix for this and the user_* inputs: one set per IP]')
row('user_sent_vfnonfatalmsg_s0_i', 'input', 1, 'vferr', S, 'sr', 'SR-IOV only: the application sent a non-fatal error message for a VF')
row('user_vfnonfatalmsg_vfnum_s0_i', 'input', 11, 'vferr', S, 'sr', 'SR-IOV only: its VF number')
row('user_vfnonfatalmsg_func_num_s0_i', 'input', 3, 'vferr', S, 'sr', 'SR-IOV only: its PF number')
# ---- hard IP reconfiguration (4.12 Tbl 77)
S = f'{G} 4.12 Tbl 77'
row('p0_hip_reconfig_clk', 'input', 1, 'reconfig', S, 'I', 'guide prefix: Fig. 14 and Tbl 47 write hip_reconfig_*, Tbl 47 p<n>_hip_reconfig_clk')
row('p0_hip_reconfig_address_i', 'input', 21, 'reconfig', S)
row('p0_hip_reconfig_read_i', 'input', 1, 'reconfig', S)
row('p0_hip_reconfig_readdata_o', 'output', 8, 'reconfig', S)
row('p0_hip_reconfig_readdatavalid_o', 'output', 1, 'reconfig', S)
row('p0_hip_reconfig_write_i', 'input', 1, 'reconfig', S)
row('p0_hip_reconfig_writedata_i', 'input', 8, 'reconfig', S)
row('p0_hip_reconfig_waitrequest_o', 'output', 1, 'reconfig', S)
# ---- optional, documented only
S = f'{G} 4.11 Tbl 76'
for n, d, w in (('cii_req_o', 'output', 1), ('cii_hdr_poisoned_o', 'output', 1), ('cii_hdr_first_be_o', 'output', 4),
                ('cii_func_num_o', 'output', 3), ('cii_wr_vf_active_o', 'output', 1), ('cii_vf_num_o', 'output', 11),
                ('cii_wr_o', 'output', 1), ('cii_addr_o', 'output', 10), ('cii_dout_o', 'output', 32),
                ('cii_override_en_i', 'input', 1), ('cii_override_din_i', 'input', 32), ('cii_halt_i', 'input', 1)):
    row('p0_' + n, d, w, 'cii', S, 'cii', 'Configuration Intercept Interface (EP only), optional')
S = f'{G} 4.14'
for n, d, w in (('prs_event_valid_i', 'input', 1), ('prs_event_i', 'input', 2), ('prs_event_func_i', 'input', 3)):
    row('p0_' + n, d, w, 'prs', S, 'opt', 'Page Request Service event interface (EP only), optional')


def _width(r, cls, mode):
    if r['group'] == 'serial':
        return LANES[mode]
    if cls == 'x4':
        return X4_W.get(r['name'], r['w'][1])
    return r['w'][0 if cls == 'x16' else 1]


def ports(mode, sriov=False, include_opt=False, cii=False, rp=None, hp=False, par=False, roles=None, opt=()):
    """[(name, dir, width, row)] for `mode`: the shared ports (clock, reference clocks, PERST, serial lanes) then every port's own group `p<k>_...`. The VF error
    flag interface (flag `sr`) only with `sriov` and on Port 0; the CII (flag `cii`) with `cii`; optional-interface rows only with include_opt (all of them) or in a group of
    `opt` (names of OPT_GROUPS: the groups the configuration enables; `par` = the byte parity group driven by the shell core, see gen_shell.py). `roles`: the role of each
    port (`ep` `rp` `up` `dn`, TLP Bypass Upstream / Downstream): a TLP Bypass port has neither the EP-only, the Root Port-only nor the EP/RP rows (`app_init_rst_i` only Downstream)."""
    enabled = {n for g in opt for n in OPT_GROUPS[g]}
    if par:
        enabled |= set(OPT_GROUPS['parity'])
    classes = BIF[mode]
    if rp is None:
        rp = ROLE[mode] == 'rp'
    if roles is None:
        roles = ['rp' if rp else 'ep'] * len(classes)

    def keep(r, k):
        f = r['flag']
        role = roles[k]
        if role in BP_ROLES:
            if r['name'] in EP_ONLY or r['name'] in NOT_BP or f in ('sr', 'cii', 'hp'):
                return include_opt
            if f == 'rp':
                return include_opt or (role == 'dn' and r['name'] == 'p0_app_init_rst_i')
            if f == 'opt':
                return include_opt or r['name'] in enabled or r['name'] == 'p0_rx_st_tlp_abort_o'
            return True
        rp = role == 'rp'
        if rp and r['name'] in EP_ONLY:
            return include_opt
        if f == 'rp':
            return rp or include_opt
        if rp and f in ('sr', 'cii'):
            return include_opt   # no SR-IOV, no CII on a Root Port
        if f == 'opt':
            return include_opt or r['name'] in enabled
        if f == 'hp':
            return (rp and hp) or include_opt
        if f == 'cii':
            return cii or include_opt
        if f == 'sr':
            return (sriov or include_opt) and k == 0
        return True

    out = [(r['name'], r['dir'], _width(r, classes[0], mode), r) for r in R if not r['name'].startswith('p0_') and keep(r, 0)]
    for k, cls in enumerate(classes):
        for r in R:
            n = r['name']
            if not n.startswith('p0_') or not keep(r, k) or (k and n == 'p0_10bits_tag_req_en_o'):
                continue
            out.append((f'p{k}_{n[3:]}', r['dir'], _width(r, cls, mode), r))
    return out


def ports_json():
    return {'doc': '683059', 'version': '26.1.1', 'modes': {m: [{'name': n, 'dir': d, 'width': w, 'group': r['group'], 'src': r['src'],
                                                                'flag': r['flag']} for n, d, w, r in ports(m, True, True)] for m in MODES}}


def gen_ports_md():
    L = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->',
         '# Intel P-tile Avalon-ST IP for PCI Express: user-facing ports (EP, x16 core)', '',
         'GENERATED by `tools/ptile/ports.py --md`; do not edit. Source of truth for the port-exact shell (`tools/ptile/gen_shell.py`) and',
         'its re-check (`tools/ptile/check_ports.py`).', '',
         '**Source document**: Intel/Altera document 683059, "P-Tile Avalon Streaming IP for PCI Express User Guide", version 26.1.1,',
         'dated 2026-10-07, read as the HTML topics of https://docs.altera.com/r/docs/683059/ (the PDF was not obtainable: intel.com',
         'refuses automated clients and docs.altera.com offers no PDF link). Local copy: `/mnt/ssd/carc-models-specs/intel-pcie/ptile-683059-26.1.1.txt`',
         '(tables and the text of the SVG figures; figure waveforms were read as rendered images). Quartus is not installed and no vendor',
         'model is used: names and widths below are the guide\'s, **not** read back from a generated IP, so every row whose spelling or width is a',
         'choice carries `I` (the guide leaves it open or contradicts itself).', '',
         '## Naming and modes', '',
         'Per-port interfaces carry the bifurcation prefix `p0_` (x16 core), `p1_` (x8), `p2_`/`p3_` (x4 cores) (guide 4.1); clocks, `refclk`,',
         '`pin_perst_n`, `ninit_done`, the serial lanes and the PHY reconfiguration interface are shared. This table is the **Port 0 endpoint**',
         'in two configurations: `x16` (1x16: two 256-bit segments, 512-bit data, 256-bit header, 64-bit prefix) and `x8` (1x8 on the x16 core:',
         'one segment, 256/128/32 bits). Gen3 x16 EP may also run a single 256-bit segment (guide Tbl 45 note 4): not generated (gap).',
         'The VF error flag interface (guide 3.2.1.2.1, SR-IOV only) is generated only for an SR-IOV configuration (its own table below).',
         'The x8 (Port 1) and x4 (Ports 2/3) cores have the same interface with `p1_`/`p2_`/`p3_`, 256/128-bit data and the widths of Tbl 51; the',
         '`2x8` and `4x4` modes of `gen_shell.py` generate them (section "Port bifurcation" below).', '',
         '| port | dir | x16 | x8 | group | source | note |', '|---|---|---|---|---|---|---|']
    for r in R:
        if r['flag'] in ('opt', 'sr', 'cii', 'rp', 'hp', 'par'):
            continue
        L.append(f"| `{r['name']}` | {r['dir']} | {r['w'][0]} | {r['w'][1]} | {r['group']} | {r['src']} | {('**I** ' if r['flag'] == 'I' else '') + ('EP only. ' if r['name'] in EP_ONLY else '') + r['note']} |")
    L += ['', '## Port bifurcation (guide 3.1 Tbl 12, 4.1, 4.4 Tbl 51, F.2)', '',
          'Modes (`ptile_mode`): `x16` (1x16), `x8` (1x8 on the x16 core), `2x8` (Ports 0 and 1 x8, 256-bit data, Endpoint), `4x4` (Ports 0..3 x4, 128-bit data, **Root Port**: the guide has',
          'the x4 ports in Root Port mode only, Tbl 10 / Tbl 45 / Tbl 51 note; see "Root Port mode" below). Shared ports: `coreclkout_hip`,',
          '`refclk`, `pin_perst_n`, `ninit_done`, the serial lanes (16 in `2x8` / `4x4`: the lane map of Tbl 12 is not modelled, the lanes are not read), `vf_err_overflow_o` and',
          'the `user_*` VF error inputs. Per port `p<k>_`: every row of the table above with `p0_` replaced; the exceptions: `p<k>_10bits_tag_req_en_o` only on Port 0 (the x8 and',
          'x4 controllers have no 10-bit tag requester), the VF error flag sets only on Port 0 (Port 1 has two sets in the guide: gap), x4 `rx_st_data_o` / `tx_st_data_i` 128 bit,',
          '`rx_st_empty_o` 2 bit (**I**). Per-port independent warm resets (`p<n>_cold_perst_n_i`, `p<n>_warm_perst_n_i`, F.2) are not modelled: one PERST# resets every port.', '',
          '| mode | ports | width classes | serial lanes | ports in the generated shell |', '|---|---|---|---|---|']
    for m in MODES:
        L.append(f"| `{m}` | {len(BIF[m])} | {', '.join(BIF[m])} | {LANES[m]} | {len(ports(m))} |")
    L += ['', '## TLP Bypass (`"ptile_port_mode": "tl_bypass_upstream"` / `"tl_bypass_downstream"`; guide 3.3, Tbl 41, Appendix D)', '',
          'The IP does not process the TLPs it receives (Configuration TLPs included): they go to the application, which is the Transaction Layer ("In TLP Bypass mode, the Hard IP forwards the received',
          'Type0/1 Configuration TLPs ...", 4.4); what the application sends is not tracked. Topologies (Tbl 41): x16: UP or DN; x8x8 (`2x8`): UP/UP, UP/DN, DN/DN and the two entries with an Endpoint,',
          'EP*/UP and UP/EP* ("(*) TLP Bypass is not enabled in Endpoint mode": the port is an ordinary Endpoint, Tbl 85 "TLP Bypass Off : Endpoint": modelled, one signature for both ports, see ptile-shell.md PS14); x4x4x4x4 (`4x4`): UP/UP/UP/UP or DN/DN/DN/DN. The Port Mode is per port in a TLP Bypass IP',
          '(`port<k>_ptile_port_mode`), one role for every port in every other IP. Absent in both roles: the EP-only rows (`app_int_i`, `msi_pnd_*`, `flr_*`, 10-bit tag enables, CII, VF error flags), the Root Port rows',
          '(`int_status_o`, `apps_pm_xmt_turnoff_i`, hot plug), the EP/RP error and completion timeout interfaces ("EP/RP", Tbl 67 / 68); Downstream has `app_init_rst_i` ("RP/BP"); `rx_st_tlp_abort_o` ("bypass',
          'mode only") is present and driven (a TLP with a bad digest is forwarded with it asserted: with Strip ECRC the IP checks the digest, PT-BP-10); the Hard IP reconfiguration interface is the "User Avalon-MM interface" of 3.3.3 (the Lite PCIe configuration space, TLPBYPASS_ERR_EN / _STATUS',
          'at 0x104194 / 0x104190, Tbl 42 / 43). The Configuration output `tl_cfg_*` is "not valid in that mode" (4.10) and tied 0 by the shell.', '',
          '| mode | Upstream port | Downstream port |', '|---|---|---|']
    for m in BP_TOPOLOGIES:
        L.append(f"| `{m}` | {len(ports(m, roles=['up'] * len(BIF[m])))} ports | {len(ports(m, roles=['dn'] * len(BIF[m])))} ports |")
    L += ['', f"x8x8 mixed (`2x8`): UP/DN {len(ports('2x8', roles=['up', 'dn']))} ports.", '']
    L += ['', '## Root Port mode (`4x4`)', '',
          'In Configuration Mode 2 every port is a Root Port (guide Tbl 10 "RP/BP", 3.1 Tbl 12): the user\'s logic is the root port, the model is the device behind it. The port list of a',
          'Root Port differs from the endpoint\'s (the "EP" / "RP" column of each table of chapter 4): **absent** (EP only): `app_int_i`, `10bits_tag_req_en_o`, `msi_pnd_*`, all `flr_*`',
          '(no SR-IOV, FLR, CII, PRS, VF error flags either: a Root Port has one PF); **present** (RP only): `int_status_o`, `apps_pm_xmt_turnoff_i`, `app_init_rst_i`; the Hard IP',
          'reconfiguration interface is always enabled (4.12: "always enabled in the Root Port or TLP Bypass mode") and is how the application reaches the Root Port\'s own configuration',
          'space (Type 1 header). `tl_cfg_*` reports that space. Hot plug (`sys_*`, 4.8, optional) is generated with `hot_plug_enabled` (section below). Requests the application sends carry a zero requester ID field',
          '(`tx_st_hdr_i[95:80]`; the IP supplies the Root Port\'s ID). Rules PT-RP-01..03.', '',
          '| port | dir | x16 | x8 | source | note |', '|---|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'rp':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w'][0]} | {r['w'][1]} | {r['src']} | {r['note']} |")
    L += ['', '## Hot plug interface (Root Port, `hot_plug_enabled`)', '',
          'Guide 4.8 Tbl 70 ("This interface is available only if the Slot Status Register of the PCI Express Capability Structure is enabled"): eight inputs of the Root Port; the guide\'s rev. history removed `sys_aux_pwr_det_i` from it',
          '(the `pm` row above stays: `[I]`). Unlike the R-tile (whose Tbl 64 has states only) the P-tile has the `*_chged_i` events as inputs: they set Slot Status MRL Sensor Changed / Presence Detect',
          'Changed, the `*_state_i` inputs are the MRL Sensor State / Presence Detect State / interlock bits. Generated for a Root Port only.', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'hp':
            L.append(f"| `{r['name']}` | {r['dir']} | 1 | {r['src']} | {r['note']} |")
    L += ['', '## Byte parity ports (`parity_enabled`: "Enable Byte Parity Ports on Avalon-ST Interface", guide 4.4.2 Tbl 52, 4.4.5 Tbl 56)', '',
          'One parity bit per byte of the data, header and prefix buses (x16: [63:0] / [31:0] / [7:0], x8: [31:0] / [15:0] / [3:0], x4: [15:0] / [15:0] / [3:0]); `rx_par_err_o` / `tx_par_err_o` are one-cycle error pulses ("The IP core transmits TX TLP packets',
          'even when a parity error is detected"). The parity function (odd or even) is not stated: `[I]` the bit is the XOR of the byte (even parity), as the R-tile guide spells out for its 32:1 XOR.', '',
          '| port | dir | x16 | x8 | source | note |', '|---|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'par':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w'][0]} | {r['w'][1]} | {r['src']} | {r['note']} |")
    L += ['', '## SR-IOV ports (generated when the configuration enables SR-IOV: `"vf_count_pf<n>"` > 0)', '',
          'The VF error flag interface (guide 3.2.1.2.1). Tied 0 / not read by the shell (no VF error is generated: `[I]` the shell has no poisoned or aborted',
          'VF request path); the application may still use `p0_flr_*_vf*` (always present), `rx_st_vf_*` and the `tx_st_hdr_i` VF fields.', '',
          '| port | dir | x16 | x8 | source | note |', '|---|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'sr':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w'][0]} | {r['w'][1]} | {r['src']} | {r['note']} |")
    L += ['', '## Optional interfaces (documented; the `abort` and `parity` groups are generated on request)', '',
          'Present only when the corresponding GUI option is enabled; the shell does not instantiate them (a design that enables one needs',
          'that group added to the shell: gap).', '', '| port | dir | width | source |', '|---|---|---|---|']
    for r in R:
        if r['flag'] in ('opt', 'cii'):
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w'][0] if r['w'][0] == r['w'][1] else str(r['w'][0]) + ' (x8: ' + str(r['w'][1]) + ')'} | {r['src']} |")
    n16 = len(ports('x16')); n8 = len(ports('x8'))
    s16 = len(ports('x16', True)) - n16
    L += ['', f'{n16} default ports in x16 mode, {n8} in x8 mode (counts include the shared clock/reset/serial ports); SR-IOV adds {s16}.', '',
          '## Data and header formats (guide 4.4)', '',
          '* Header bus per segment: 128 bits, the TLP header with **DW0 in bits [127:96]** (the first byte of the header DW is the most',
          '  significant byte: guide 4.4.1; consistent with `tx_st_hdr_i[95:80]` carrying the Requester/Completer ID field of DW1). A 3-DW header',
          '  occupies [127:32]; the content of [31:0] is **I** (Fig. 16 is a bitmap image the guide does not describe in text).',
          '* Data bus per segment: 256 bits = 8 DWs; the first byte of a data DW is the **least** significant byte of the DW on the bus (4.4.1).',
          '* TLP prefix: 32 bits per segment, big endian (Fmt in [31:29], Type in [28:24]); all zero if there is no prefix (Tbl 52, 56).',
          '* TX header ID field: `tx_st_hdr_i[95:84]` = vf_num[11:0], `[83]` = vf_active, `[82:80]` = func_num[2:0] replace the Requester /',
          '  Completer ID (Tbl 56); with SR-IOV off vf_active must be 0 and vf_num may be anything; a valid function number is required.',
          '  The IP supplies the bus/device number (**I**: the guide does not say so in words for EP; R-tile 4.3.1.4 Tbl 58 does: "in EP mode it',
          '  automatically calculates the Completer/Requester ID").', '',
          '## tl_cfg multiplexing (guide 4.10 Tbl 74), used by applications to build MSI/MSI-X writes', '',
          'There is no MSI/MSI-X request port: the application forms the MWr (guide 4.6.2, 4.6.3) from `tl_cfg` addresses 0x06..0x0D and',
          '0x1D (MSI address, upper address, mask, data, extended data), 0x0C bits [7:0] (MSI enable/size, MSI-X enable/function mask), 0x00',
          '(bus master/memory enable, MPS, MRRS), 0x01 (device/bus number), 0x05 (link speed), 0x1C (link width). `tl_cfg_func_o` steps through the',
          'enabled PFs; the order and rate of the address sequence are **I** (Fig. 40 shows 0x00..0x02 for PF0, then PF1 0x00.., then PF0 0x03).', '']
    return '\n'.join(L) + '\n'


if __name__ == '__main__':
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
    if '--md' in sys.argv:
        open(os.path.join(root, 'docs', 'ref', 'intel_ptile_ports.md'), 'w').write(gen_ports_md())
    if '--json' in sys.argv:
        json.dump(ports_json(), open(os.path.join(root, 'docs', 'ref', 'intel_ptile_ports.json'), 'w'), indent=1)
    if '--check' in sys.argv:
        md = open(os.path.join(root, 'docs', 'ref', 'intel_ptile_ports.md')).read()
        if md != gen_ports_md():
            raise SystemExit('intel_ptile_ports.md is stale: run tools/ptile/ports.py --md')
    print(f'ports: x16 {len(ports("x16"))} x8 {len(ports("x8"))} (+{len(ports("x16", False, True)) - len(ports("x16"))} optional)')
