#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The user-facing port table of Intel's F-tile Avalon-ST IP for PCI Express, as data (single source of truth).

Everything here is transcribed from the user guide, Intel/Altera document 683140 "F-Tile Avalon Streaming IP for PCI Express User
Guide" (UG-20331, 2026.10.08, Quartus Prime Design Suite 25.3), section/table cited per row (SRC). `gen_ports_md()` renders
docs/ref/intel_ftile_ports.md, `ports_json()` the JSON the shell generator and the port re-check read. Names are the guide's:
the guide's bifurcation prefix p#_ is applied to the per-port interfaces (guide 5.1: "p0: x16 core, p1: x8 core, p2: x4_0 core, p3: x4_1
core"); clocks, refclk0..3, pcie_systempll_clk, pin_perst_n, ninit_done, the serial lanes and the PHY reconfiguration interface are
shared (no prefix). The guide is inconsistent in places (`refclk[3:0]` in Fig. 5-1 and refclk0..refclk3 in Tbl 5-3, cii_vf_num_o [6:0] in
Tbl 5-20 and [10:0] in Fig. 5-1, `p#_vf_err_num_s0_o` / `p#_vf_err_func_num_s0_o`, `app_ready_entr_l23_i` / `apps_ready_entr_l23_i`); every
name or width that is a choice is flagged I (the guide leaves it open or contradicts itself).

The F-tile's Avalon-ST interface is the P-tile's (one 128-bit header, 256-bit data, 32-bit prefix per segment, `tx_cdts_limit`
credit limits, `tl_cfg` configuration output): this table differs from `tools/ptile/ports.py` where the F-tile guide differs
(reference clocks, `pcie_systempll_clk`, `xcvr_reconfig_*`, `p#_` prefix of the VF error user inputs, the completion timeout port, the roles
of Tbl 3-1).

Modes (guide Tbl 3-1 topologies): `x16` = 1x16 (A EP, D RP, E UP, L DN: two 256-bit segments, 512-bit data), `x8` = 1x8 on the x16 core
(I EP, K RP: one 256-bit segment), `x4` = 1x4 (H EP, R RP, Q DN: one 128-bit segment), `2x8` = x16 core + x8 core (B EP/EP, S RP/RP, F UP/UP,
M DN/DN, O EP/UP, P UP/DN), `4x4` = four x4 cores (C RP, G UP, N DN). The 2x4 bifurcation (Topology J) is not modelled. Widths are (x16, x8).
"""
import json
import os
import sys

G = '683140 UG-20331 2026.10.08'
MODES = ('x16', 'x8', 'x4', '2x8', '4x4')
BIF = {'x16': ('x16',), 'x8': ('x8',), 'x4': ('x4',), '2x8': ('x8', 'x8'), '4x4': ('x4',) * 4}
ROLE = {'x16': 'ep', 'x8': 'ep', 'x4': 'ep', '2x8': 'ep', '4x4': 'rp'}
# rows that exist in Endpoint mode only (the "EP" column of the tables of chapter 5) and in Root Port mode only
EP_ONLY = {'p0_app_int_i', 'p0_10bits_tag_req_en_o', 'p0_msi_pnd_func_i', 'p0_msi_pnd_addr_i', 'p0_msi_pnd_byte_i', 'p0_flr_rcvd_pf_o', 'p0_flr_rcvd_vf_o',
           'p0_flr_rcvd_pf_num_o', 'p0_flr_rcvd_vf_num_o', 'p0_flr_completed_pf_i', 'p0_flr_completed_vf_i', 'p0_flr_completed_pf_num_i', 'p0_flr_completed_vf_num_i'}
RP_ONLY = {'p0_int_status_o', 'p0_apps_pm_xmt_turnoff_i', 'p0_app_init_rst_i'}
LANES = {'x16': 16, 'x8': 8, 'x4': 4, '2x8': 16, '4x4': 16}
X4_W = {'p0_rx_st_data_o': 128, 'p0_tx_st_data_i': 128, 'p0_rx_st_empty_o': 2, 'p0_rx_st_data_par_o': 16, 'p0_tx_st_data_par_i': 16}
# Roles a mode may have (Tbl 3-1): x16 A / D, x8 I / K, x4 H / R, x8x8 B / S, x4x4x4x4 C (Root Port only: no Endpoint topology of four x4 cores)
ROLES = {'x16': ('ep', 'rp'), 'x8': ('ep', 'rp'), 'x4': ('ep', 'rp'), '2x8': ('ep', 'rp'), '4x4': ('rp',)}
# TLP Bypass (guide 3.3, Tbl 3-1: E UP x16, L DN x16, F UP/UP, M DN/DN, O EP/UP, P UP/DN, G UP x4 x4, N DN x4 x4, Q DN x4 (Gen3)):
BP_ROLES = ('up', 'dn')
BP_TOPOLOGIES = {'x16': (('up',), ('dn',)), '2x8': (('up', 'up'), ('up', 'dn'), ('dn', 'dn'), ('ep', 'up')), '4x4': (('up',) * 4, ('dn',) * 4), 'x4': (('dn',),)}
# rows a TLP Bypass port does not have: the "EP/RP" rows of the error interface (`app_err_*`, "not available or applicable for ... TLP Bypass mode", Tbl 5-13); the completion
# timeout port is EP/RP/BP (Tbl 5-16) and stays; `app_init_rst_i` is "RP/BP" (Downstream), `rx_st_tlp_abort_o` "BP" (both)
NOT_BP = {'p0_app_err_valid_i', 'p0_app_err_hdr_i', 'p0_app_err_info_i', 'p0_app_err_func_num_i'}
# shared rows present only in some modes (Tbl 5-3: refclk0 for 1x16 / 1x8 / 1x4, refclk1 "for 2x8, 2x4 or 4x4 mode", refclk2 / refclk3 "for 4x4 mode only")
MODE_ONLY = {'refclk1': ('2x8', '4x4'), 'refclk2': ('4x4',), 'refclk3': ('4x4',)}

# (name, dir, (w_x16, w_x8), group, source, flag, note)   flag: '' = as the guide; 'I' = the guide leaves a detail open;
# 'opt' = optional interface not in the shell's default port set (documented, not generated)
R = []

# Optional interface groups the shell can generate (`gen_shell.py` options `rx_abort_ports`, `byte_parity_ports`, `phy_reconfig_enabled`): the rows of each group
OPT_GROUPS = {
    'abort': ('p0_rx_st_tlp_abort_o',),
    'parity': ('p0_rx_st_data_par_o', 'p0_rx_st_hdr_par_o', 'p0_rx_st_tlp_prfx_par_o', 'p0_rx_par_err_o',
               'p0_tx_st_data_par_i', 'p0_tx_st_hdr_par_i', 'p0_tx_st_tlp_prfx_par_i', 'p0_tx_par_err_o'),
    'phyrc': ('xcvr_reconfig_clk', 'xcvr_reconfig_address', 'xcvr_reconfig_read', 'xcvr_reconfig_readdata', 'xcvr_reconfig_readdatavalid', 'xcvr_reconfig_write',
              'xcvr_reconfig_writedata', 'xcvr_reconfig_waitrequest'),
}
# a byte-parity output and the bus it is the parity of (one bit per byte)
PARITY_OF = {'p0_rx_st_data_par_o': 'p0_rx_st_data_o', 'p0_rx_st_hdr_par_o': 'p0_rx_st_hdr_o', 'p0_rx_st_tlp_prfx_par_o': 'p0_rx_st_tlp_prfx_o'}


def row(name, d, w, grp, src, flag='', note=''):
    w = (w, w) if isinstance(w, int) else w
    R.append(dict(name=name, dir=d, w=w, group=grp, src=src, flag=flag, note=note))


# ---- clocks and resets (5.2, Tbl 5-3 / 5-4)
S = f'{G} Tbl 5-3'
row('coreclkout_hip', 'output', 1, 'clock', S, '', 'Application clock; Gen3 250 MHz; Gen4 350 / 400 / 450 / 500 MHz, 175 .. 250 MHz in the x16 (Tbl 5-1)')
row('refclk0', 'input', 1, 'clock', S, 'I', 'input reference clock for 1x16, 1x8 or 1x4 mode (Fig. 5-1 draws refclk[3:0]); the shell reads none (no PHY)')
row('refclk1', 'input', 1, 'clock', S, 'I', 'separate refclk for 2x8, 2x4 or 4x4 mode; not read')
row('refclk2', 'input', 1, 'clock', S, 'I', 'separate refclk for 4x4 mode only; not read')
row('refclk3', 'input', 1, 'clock', S, 'I', 'separate refclk for 4x4 mode; not read')
row('pcie_systempll_clk', 'input', 1, 'clock', S, '', 'System PLL clock from the "F-Tile Reference and SystemPLL Clocks" IP, twice the PLD clock frequency; not read')
row('p0_hip_reconfig_clk', 'input', 1, 'clock', S, '', 'clock of the hip_reconfig interface (50 .. 125 MHz); not read (the interface is served on coreclkout_hip)')
S = f'{G} Tbl 5-4'
row('pin_perst_n', 'input', 1, 'reset', S, '', 'PERST# (async, active low)')
row('p0_pin_perst_n', 'output', 1, 'reset', S, '', 'PERST# status indication for port#')
row('ninit_done', 'input', 1, 'reset', S, '', 'high = FPGA not yet configured (Reset Release IP output)')
row('p0_reset_status_n', 'output', 1, 'reset', S, '', 'held low until the PCIe port is out of reset; sync to coreclkout_hip')
# ---- serial (Tbl 5-5)
S = f'{G} Tbl 5-5'
row('tx_p_out', 'output', (16, 8), 'serial', S, '', 'b = lanes (Tbl 5-2)')
row('tx_n_out', 'output', (16, 8), 'serial', S)
row('rx_p_in', 'input', (16, 8), 'serial', S)
row('rx_n_in', 'input', (16, 8), 'serial', S)
# ---- Avalon-ST RX (Tbl 5-6); widths Tbl 5-1, Tbl 5-2
S = f'{G} Tbl 5-6'
row('p0_rx_st_data_o', 'output', (512, 256), 'rx', S, '', 'x16: two 256-bit segments [511:256], [255:0]; a TLP ending in the lower 256 bits may be followed by one starting in the upper 256 bits')
row('p0_rx_st_hdr_o', 'output', (256, 128), 'rx', S, '', 'x16: two 128-bit segments; DW0 at the segment MSB end (Fig. 3-16)')
row('p0_rx_st_tlp_prfx_o', 'output', (64, 32), 'rx', S, '', 'first TLP prefix per segment, big endian; all zero if none')
row('p0_rx_st_sop_o', 'output', (2, 1), 'rx', S)
row('p0_rx_st_eop_o', 'output', (2, 1), 'rx', S)
row('p0_rx_st_valid_o', 'output', (2, 1), 'rx', S)
row('p0_rx_st_empty_o', 'output', (6, 3), 'rx', S, '', 'DWs that are empty in the eop cycle; not valid without eop')
row('p0_rx_st_ready_i', 'input', 1, 'rx', S, '', 'readyLatency 27 (Tbl 5-6, Fig. 3-20)')
row('p0_rx_st_bar_range_o', 'output', (6, 3), 'rx', S, '', 'EP; 000..101 mem BAR0..5, 110 I/O, 111 expansion ROM; with sop & valid')
row('p0_rx_st_func_num_o', 'output', (6, 3), 'rx', S, '', 'EP; target PF number, with sop (multiplexed with rx_st_hdr_o in the x4 configuration: the shell keeps separate ports)')
row('p0_rx_st_vf_active_o', 'output', (2, 1), 'rx', S, '', 'EP; targets a VF; with sop')
row('p0_rx_st_vf_num_o', 'output', (22, 11), 'rx', S, '', 'EP; with vf_active & sop')
row('p0_rx_st_tlp_abort_o', 'output', (2, 1), 'rx', S, 'opt', 'bypass mode only (ECRC error); optional group `abort`')
row('p0_rx_st_data_par_o', 'output', (64, 32), 'rx', S, 'opt', 'not available when ECC is enabled; optional group `parity`')
row('p0_rx_st_hdr_par_o', 'output', (32, 16), 'rx', S, 'opt', 'parity option')
row('p0_rx_st_tlp_prfx_par_o', 'output', (8, 4), 'rx', S, 'opt', 'parity option')
row('p0_rx_par_err_o', 'output', 1, 'rx', S, 'opt', 'parity option')
# ---- RX flow control (Tbl 5-7)
S = f'{G} Tbl 5-7'
row('p0_rx_buffer_limit_i', 'input', 12, 'credit', S, '', 'optional interface (disabled by default: infinite application RX buffer); in TLPs')
row('p0_rx_buffer_limit_tdm_idx_i', 'input', 2, 'credit', S, '', '00 P, 01 NP, 10 CPL, 11 reserved')
# ---- Avalon-ST TX (Tbl 5-8)
S = f'{G} Tbl 5-8'
row('p0_tx_st_data_i', 'input', (512, 256), 'tx', S)
row('p0_tx_st_hdr_i', 'input', (256, 128), 'tx', S, '', 'hdr[95:84] vf_num, [83] vf_active, [82:80] func_num replace the requester/completer ID')
row('p0_tx_st_tlp_prfx_i', 'input', (64, 32), 'tx', S)
row('p0_tx_st_sop_i', 'input', (2, 1), 'tx', S)
row('p0_tx_st_eop_i', 'input', (2, 1), 'tx', S)
row('p0_tx_st_valid_i', 'input', (2, 1), 'tx', S)
row('p0_tx_st_ready_o', 'output', 1, 'tx', S, '', 'readyLatency three cycles (Tbl 5-8)')
row('p0_tx_st_err_i', 'input', (2, 1), 'tx', S, '', 'with eop: nullify the packet')
row('p0_tx_st_data_par_i', 'input', (64, 32), 'tx', S, 'opt', 'parity option (group `parity`): the application may provide the parity of every byte when ECC is off')
row('p0_tx_st_hdr_par_i', 'input', (32, 16), 'tx', S, 'opt', 'parity option')
row('p0_tx_st_tlp_prfx_par_i', 'input', (8, 4), 'tx', S, 'opt', 'parity option')
row('p0_tx_par_err_o', 'output', 1, 'tx', S, 'opt', 'parity option: a parity error during TX TLP transmission (the IP transmits the TLP anyway)')
# ---- TX flow control (Tbl 5-9)
S = f'{G} Tbl 5-9'
row('p0_tx_cdts_limit_o', 'output', 16, 'credit', S, '', 'cumulative link-partner credit limit, rolls over; header types use the low 12 bits')
row('p0_tx_cdts_limit_tdm_idx_o', 'output', 3, 'credit', S, '', '000 PH 001 NPH 010 CPLH 011 rsv 100 PD 101 NPD 110 CPLD 111 rsv')
# ---- tags (Tbl 5-15)
row('p0_10bits_tag_req_en_o', 'output', 8, 'tag', f'{G} Tbl 5-15', '', 'per PF; x16 core (Port 0) only; the shell drives bit 0 from Device Control 2 bit 12 of PF0')
# ---- hard IP status (Tbl 5-12)
S = f'{G} Tbl 5-12'
row('p0_link_up_o', 'output', 1, 'status', S)
row('p0_dl_up_o', 'output', 1, 'status', S)
row('p0_ltssm_state_o', 'output', 6, 'status', S, '', '6\'h11 = S_L0 (encoding in Tbl 5-12)')
row('p0_surprise_down_err_o', 'output', 1, 'status', S, 'I', 'Tbl 5-12 says BP DN, Tbl 5-17 and Fig. 5-1 list it with the Power Management interface (EP/RP/BP); asynchronous')
# ---- interrupts (5.6)
row('p0_app_int_i', 'input', 8, 'irq', f'{G} Tbl 5-10', '', 'EP; one INTx per PF; hold >= 8 cycles; high->low = Deassert_INTx')
row('p0_int_status_o', 'output', 1, 'irq', f'{G} Tbl 5-10', 'rp', 'RP only: legacy interrupts the Root Port receives (the source is logged in the Root Port Interrupt Status registers)')
S = f'{G} Tbl 5-11'
row('p0_msi_pnd_func_i', 'input', 3, 'irq', S)
row('p0_msi_pnd_addr_i', 'input', 2, 'irq', S)
row('p0_msi_pnd_byte_i', 'input', 8, 'irq', S)
# ---- error (Tbl 5-13), completion timeout (Tbl 5-16)
S = f'{G} Tbl 5-13'
row('p0_serr_out_o', 'output', 1, 'error', S)
row('p0_hip_enter_err_mode_o', 'output', 1, 'error', S)
row('p0_app_err_valid_i', 'input', 1, 'error', S)
row('p0_app_err_hdr_i', 'input', 32, 'error', S, '', 'header+prefix over five cycles')
row('p0_app_err_info_i', 'input', 13, 'error', S, '', 'bit map in Tbl 5-13')
row('p0_app_err_func_num_i', 'input', 3, 'error', S)
row('p0_cpl_timeout_o', 'output', 1, 'error', f'{G} Tbl 5-16', '', 'asserted as long as the completion timeout FIFO in the Hard IP is not empty (details through the User Avalon-MM interface)')
# ---- power management (Tbl 5-17)
S = f'{G} Tbl 5-17'
row('p0_pm_state_o', 'output', 3, 'pm', S, '', '000 L0/IDLE 001 L0s 010 L1 011 L2 100 L3')
row('p0_pm_dstate_o', 'output', 32, 'pm', S, '', 'four bits per PF: 0001 D0, 1000 D3, others uninitialized or invalid; asynchronous')
row('p0_apps_pm_xmt_pme_i', 'input', 8, 'pm', S)
row('p0_app_ready_entr_l23_i', 'input', 1, 'pm', S, 'I', 'Tbl 5-17 app_ready_entr_l23_i, Fig. 5-1 apps_ready_entr_l23_i')
row('p0_apps_pm_xmt_turnoff_i', 'input', 1, 'pm', S, 'rp', 'RP only: PME_Turn_Off message request')
row('p0_app_init_rst_i', 'input', 1, 'pm', S, 'rp', 'RP / TLP Bypass only: initiate a hot reset')
row('p0_app_req_retry_en_i', 'input', 8, 'pm', S, '', 'one bit per PF (EP)')
row('p0_sys_aux_pwr_det_i', 'input', 1, 'pm', S, '', 'EP/BP; tie 0 (no L2)')
row('p0_app_xfer_pending_i', 'input', 1, 'pm', S)
# ---- hot plug (Tbl 5-18, RP only: `hot_plug_enabled`)
S = f'{G} Tbl 5-18'
for n, d_ in (('sys_atten_button_pressed_i', 'sets the Attention Button Pressed bit in the Slot Status register'), ('sys_pwr_fault_det_i', 'the power controller detected a power fault: Power Fault Detected'),
              ('sys_mrl_sensor_chged_i', 'the state of the MRL sensor has changed: MRL Sensor Changed'), ('sys_pre_det_chged_i', 'the state of the card presence detector has changed: Presence Detect Changed'),
              ('sys_cmd_cpled_int_i', 'the Hot Plug controller completed a command: Command Completed'), ('sys_pre_det_state_i', 'a card is present in the slot (1) or not (0): Presence Detect State'),
              ('sys_mrl_sensor_state_i', 'MRL Sensor State: 0 closed, 1 open'), ('sys_eml_interlock_engaged_i', 'electromechanical interlock engaged: its status bit in the Slot Status register')):
    row('p0_' + n, 'input', 1, 'hotplug', S, 'hp', 'RP only, optional (hot plug): ' + d_)
# ---- configuration output (Tbl 5-19, Tbl 3-14)
S = f'{G} Tbl 5-19'
row('p0_tl_cfg_ctl_o', 'output', 16, 'cfg', S, '', 'TDM: value selected by tl_cfg_add_o (Tbl 3-14)')
row('p0_tl_cfg_add_o', 'output', 5, 'cfg', S)
row('p0_tl_cfg_func_o', 'output', 3, 'cfg', S)
row('p0_dl_timer_update_o', 'output', 1, 'cfg', S)
# ---- FLR (Tbl 5-24)
S = f'{G} Tbl 5-24'
row('p0_flr_rcvd_pf_o', 'output', 8, 'flr', S, '', 'stays high until flr_completed_pf_i; 100 ms limit')
row('p0_flr_rcvd_vf_o', 'output', 1, 'flr', S)
row('p0_flr_rcvd_pf_num_o', 'output', 3, 'flr', S)
row('p0_flr_rcvd_vf_num_o', 'output', 11, 'flr', S)
row('p0_flr_completed_pf_i', 'input', 8, 'flr', S)
row('p0_flr_completed_vf_i', 'input', 1, 'flr', S)
row('p0_flr_completed_pf_num_i', 'input', 3, 'flr', S)
row('p0_flr_completed_vf_num_i', 'input', 11, 'flr', S)
# ---- VF error flag interface (Tbl 5-26, EP, SR-IOV only): 4 sets s0..s3 on the x16 core
S = f'{G} Tbl 5-26'
for k in range(4):
    row(f'p0_vf_err_poisonedwrreq_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Poisoned Write Request was received (set s%d)' % k)
    row(f'p0_vf_err_poisonedcompl_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Poisoned Completion was received')
    row(f'p0_vf_err_ur_posted_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Posted UR request was received')
    row(f'p0_vf_err_ca_postedreq_s{k}_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: a Posted CA request was received [I: Tbl 5-26 spells it ca_postedreq, Fig. 5-1 ca_posted]')
    row(f'p0_vf_err_vf_num_s{k}_o', 'output', 11, 'vferr', S, 'sr', 'SR-IOV only: the VF with the error')
    row(f'p0_vf_err_func_num_s{k}_o', 'output', 3, 'vferr', S, 'sr', 'SR-IOV only: the PF of that VF [I: Tbl 5-26 spells it vf_err_num_s0_o, Fig. 5-1 vf_err_func_num]')
row('p0_vf_err_overflow_o', 'output', 1, 'vferr', S, 'sr', 'SR-IOV only: VF error FIFO overflow')
row('p0_user_sent_vfnonfatalmsg_s0_i', 'input', 1, 'vferr', S, 'sr', 'SR-IOV only: the application sent a non-fatal error message for a VF')
row('p0_user_vfnonfatalmsg_vfnum_s0_i', 'input', 11, 'vferr', S, 'sr', 'SR-IOV only: its VF number')
row('p0_user_vfnonfatalmsg_func_num_s0_i', 'input', 3, 'vferr', S, 'sr', 'SR-IOV only: its PF number')
# ---- hard IP reconfiguration (Tbl 5-21)
S = f'{G} Tbl 5-21'
row('p0_hip_reconfig_address', 'input', 21, 'reconfig', S, '', 'Avalon-MM address (Fig. 5-1 and Tbl 5-21 spell it without `_i`)')
row('p0_hip_reconfig_read', 'input', 1, 'reconfig', S)
row('p0_hip_reconfig_readdata', 'output', 8, 'reconfig', S)
row('p0_hip_reconfig_readdatavalid', 'output', 1, 'reconfig', S)
row('p0_hip_reconfig_write', 'input', 1, 'reconfig', S)
row('p0_hip_reconfig_writedata', 'input', 8, 'reconfig', S)
row('p0_hip_reconfig_waitrequest', 'output', 1, 'reconfig', S)
# ---- PHY reconfiguration (Tbl 5-22): shared, optional ("You can enable the PHY reconfiguration interface from the Top Level Settings in the GUI")
S = f'{G} Tbl 5-22'
row('xcvr_reconfig_clk', 'input', 1, 'phyrc', S, 'opt', 'PHY reconfiguration clock (50 .. 125 MHz); optional group `phyrc`')
row('xcvr_reconfig_address', 'input', 25, 'phyrc', S, 'opt', 'bits [24:21] select the channel')
row('xcvr_reconfig_read', 'input', 1, 'phyrc', S, 'opt', '')
row('xcvr_reconfig_readdata', 'output', 8, 'phyrc', S, 'opt', '')
row('xcvr_reconfig_readdatavalid', 'output', 1, 'phyrc', S, 'opt', '')
row('xcvr_reconfig_write', 'input', 1, 'phyrc', S, 'opt', '')
row('xcvr_reconfig_writedata', 'input', 8, 'phyrc', S, 'opt', '')
row('xcvr_reconfig_waitrequest', 'output', 1, 'phyrc', S, 'opt', '')
# ---- optional, documented only
S = f'{G} Tbl 5-20'
for n, d, w in (('cii_req_o', 'output', 1), ('cii_hdr_poisoned_o', 'output', 1), ('cii_hdr_first_be_o', 'output', 4),
                ('cii_func_num_o', 'output', 3), ('cii_wr_vf_active_o', 'output', 1), ('cii_vf_num_o', 'output', 11),
                ('cii_wr_o', 'output', 1), ('cii_addr_o', 'output', 10), ('cii_dout_o', 'output', 32),
                ('cii_override_en_i', 'input', 1), ('cii_override_din_i', 'input', 32), ('cii_halt_i', 'input', 1)):
    row('p0_' + n, d, w, 'cii', S, 'cii', 'Configuration Intercept Interface (EP only), optional' + (' [I: Tbl 5-20 gives [6:0], Fig. 5-1 and the P-tile [10:0]: the shell follows the figure]' if n == 'cii_vf_num_o' else ''))
S = f'{G} Tbl 5-23'
for n, d, w in (('prs_event_valid_i', 'input', 1), ('prs_event_i', 'input', 2), ('prs_event_func_i', 'input', 3)):
    row('p0_' + n, d, w, 'prs', S, 'opt', 'Page Request Service event interface (EP only), optional')
S = f'{G} Tbl 5-25'
for n, d, w in (('ptm_clk_updated_o', 'output', 1), ('ptm_local_clock_o', 'output', 64), ('ptm_context_valid_o', 'output', 1), ('ptm_manual_update_i', 'input', 1)):
    row(n, d, w, 'ptm', S, 'opt', 'PTM interface (EP only, shared by the ports: no p# prefix in Fig. 5-1 / Tbl 5-25), optional; not modelled')
S = f'{G} Tbl 5-27'
for n, d, w in (('virtio_pcicfg_vfaccess_o', 'output', 1), ('virtio_pcicfg_cfgwr_o', 'output', 1), ('virtio_pcicfg_cfgrd_o', 'output', 1), ('virtio_pcicfg_rdack_i', 'input', 1)):
    row('p0_' + n, d, w, 'virtio', S, 'opt', 'VirtIO PCI Configuration Access interface (EP only), optional; not modelled')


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

    out = [(r['name'], r['dir'], _width(r, classes[0], mode), r) for r in R if not r['name'].startswith('p0_') and mode in MODE_ONLY.get(r['name'], MODES) and keep(r, 0)]
    for k, cls in enumerate(classes):
        for r in R:
            n = r['name']
            if not n.startswith('p0_') or not keep(r, k) or (k and n == 'p0_10bits_tag_req_en_o'):
                continue
            out.append((f'p{k}_{n[3:]}', r['dir'], _width(r, cls, mode), r))
    return out


def ports_json():
    return {'doc': '683140', 'version': 'UG-20331 2026.10.08', 'modes': {m: [{'name': n, 'dir': d, 'width': w, 'group': r['group'], 'src': r['src'],
                                                                           'flag': r['flag']} for n, d, w, r in ports(m, True, True)] for m in MODES}}


def _rows(flag):
    out = []
    for r in R:
        if r['flag'] == flag:
            w = r['w'][0] if r['w'][0] == r['w'][1] else f"{r['w'][0]} (x8: {r['w'][1]})"
            out.append(f"| `{r['name']}` | {r['dir']} | {w} | {r['src']} | {r['note']} |")
    return out


def gen_ports_md():
    L = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->',
         '# Intel F-tile Avalon-ST IP for PCI Express: user-facing ports (EP, x16 core)', '',
         'GENERATED by `tools/ftile/ports.py --md`; do not edit. Source of truth for the port-exact shell (`tools/ftile/gen_shell.py`) and',
         'its re-check (`tools/ftile/check_ports.py`).', '',
         '**Source document**: Intel/Altera 683140, "F-Tile Avalon Streaming IP for PCI Express User Guide", UG-20331, document version 2026.10.08',
         '(Quartus Prime Design Suite 25.3); local text copy `/mnt/ssd/carc-models-specs/vendor-new/F-Tile-Avalon-ST-IP-for-PCIe-UG-683140.txt`',
         '(pdftotext of the PDF in `/root/hw-specs/vendor/altera-agilex/`). The guide is cited by table / figure number (its chapter 5 headings are not numbered).',
         'Quartus is not installed and no vendor model is used: names and widths below are the guide\'s, **not** read back from a generated IP, so every row whose',
         'spelling or width is a choice carries `I` (the guide leaves it open or contradicts itself). Rules: `docs/ref/intel_ftile_rules.md`. The interface is the',
         'P-tile\'s (`intel_ptile_ports.md`); the differences are listed in "Differences from the P-tile" below.', '',
         '## Naming and modes', '',
         'Per-port interfaces carry the bifurcation prefix `p0_` (x16 core), `p1_` (x8 core), `p2_` / `p3_` (x4_0 / x4_1 cores) (Ch. 5 Overview); clocks,',
         '`refclk0..3`, `pcie_systempll_clk`, `pin_perst_n`, `ninit_done`, the serial lanes and the PHY reconfiguration interface are shared. The table is the',
         '**Port 0 endpoint** in the single-port modes `x16` (1x16: two 256-bit segments, 512-bit data, 256-bit header, 64-bit prefix, Tbl 5-1) and `x8` (1x8 on the',
         'x16 core: one segment, 256/128/32 bits); `x4` (1x4, Topology H: one 128-bit segment). The bifurcated modes `2x8` and `4x4` repeat every `p0_` row per port.', '',
         '| port | dir | x16 | x8 | group | source | note |', '|---|---|---|---|---|---|---|']
    for r in R:
        if r['flag'] in ('opt', 'sr', 'cii', 'rp', 'hp', 'par'):
            continue
        L.append(f"| `{r['name']}` | {r['dir']} | {r['w'][0]} | {r['w'][1]} | {r['group']} | {r['src']} | {('**I** ' if r['flag'] == 'I' else '') + ('EP only. ' if r['name'] in EP_ONLY else '') + r['note']} |")
    L += ['', '## Topologies and modes (guide Tbl 3-1, Tbl 5-2)', '',
          'Modes (`ftile_mode`): `x16` (1x16: Topology A Endpoint, D Root Port, E Upstream, L Downstream), `x8` (1x8 on the x16 core: I Endpoint, K Root Port), `x4` (1x4: H Endpoint,',
          'R Root Port, Q Downstream (Gen3 only); Topology H has no CII and no PTM, at most four PFs and 16 VFs), `2x8` (x16 core + x8 core, 256-bit data each: B Endpoint/Endpoint, S Root Port/',
          'Root Port, F Upstream/Upstream, M Downstream/Downstream, O Endpoint/Upstream, P Upstream/Downstream), `4x4` (four x4 cores, 128-bit data: C Root Port, G Upstream, N Downstream; no',
          'Endpoint topology). The 2x4 bifurcation (Topology J) is not modelled. Shared ports as above; `refclk1` exists in `2x8` and `4x4`, `refclk2` / `refclk3` in `4x4` only (Tbl 5-3).',
          'Per port `p<k>_`: every `p0_` row of the table; `p<k>_10bits_tag_req_en_o` only on Port 0 ("supports the 10-bit tag Requester capability in the x16 Controller (Port 0) only", Tag Allocation);',
          'the x4 `rx_st_data_o` / `tx_st_data_i` are 128 bit and `rx_st_empty_o` is 2 bit (Tbl 5-2: "2 for p#_rx_st_empty_o") in the x4 configurations.', '',
          '| mode | ports | width classes | serial lanes | ports in the generated shell |', '|---|---|---|---|---|']
    for m in MODES:
        L.append(f"| `{m}` | {len(BIF[m])} | {', '.join(BIF[m])} | {LANES[m]} | {len(ports(m))} |")
    L += ['', '## Differences from the P-tile (`intel_ptile_ports.md`)', '',
          '* Reference clocks `refclk0..3` (one bit each, by mode) and `pcie_systempll_clk` instead of `refclk[1:0]`; `p#_hip_reconfig_clk` is a port of the clock table (Tbl 5-3).',
          '* The completion timeout interface is the single port `p#_cpl_timeout_o` (Tbl 5-16, EP/RP/BP); the P-tile\'s `cpl_timeout_avmm_*` ports do not exist.',
          '* The Hard IP reconfiguration ports are spelled `p#_hip_reconfig_address`, `_read`, `_readdata`, `_readdatavalid`, `_write`, `_writedata`, `_waitrequest` (Tbl 5-21: no `_i` / `_o`).',
          '* The VF error flag user inputs and `vf_err_overflow_o` carry the `p#_` prefix (Fig. 5-1, Tbl 5-26); the PTM interface does not (Tbl 5-25).',
          '* The optional PHY reconfiguration interface `xcvr_reconfig_*` (Tbl 5-22) and the VirtIO PCI configuration access interface (Tbl 5-27).',
          '* `i_gpio_perst#_n` (Tbl 5-4, EP/BP, with Independent Perst), `dummy_user_avmm_rst` (Tbl 5-21): documented, not generated.',
          '* `cii_vf_num_o` is 11 bits wide as in Fig. 5-1 and the P-tile; Tbl 5-20 prints `[6:0]` `[I]` (a 7-bit port would not hold the 11-bit VF numbers of `rx_st_vf_num_o`).',
          '* The configuration modes are those of Tbl 3-1 (Root Port in every mode, `x4`, `O` = EP/UP); the Avalon-ST interface, `tx_cdts_limit_*`, `rx_buffer_limit_*`, `tl_cfg_*` (Tbl 3-14) and the FLR ports are the P-tile\'s.', '',
          '## Root Port mode (`"ftile_port_mode": "root_port"`; Tbl 3-1 D, K, R, S, C)', '',
          'The user\'s logic is the root port, the model is the device behind it. **Absent** (EP only): `app_int_i`, `10bits_tag_req_en_o`, `msi_pnd_*`, all `flr_*`, the CII, the VF error flags, PRS; **present** (RP only): `int_status_o`,',
          '`apps_pm_xmt_turnoff_i`, `app_init_rst_i`. The Hard IP reconfiguration interface "must be enabled if Root Port or TLP Bypass mode is selected" (Hard IP Reconfiguration Interface) and is how the application reaches the Root Port\'s own configuration space.',
          'The requester / completer ID field of `tx_st_hdr_i[95:80]` is 0 (the IP supplies the Root Port\'s ID).', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|'] + _rows('rp')
    L += ['', '## TLP Bypass (`"ftile_port_mode": "tl_bypass_upstream"` / `"tl_bypass_downstream"`; Tbl 3-1, Appendix C)', '',
          'The IP does not process the TLPs it receives (Configuration TLPs included): they go to the application, which is the Transaction Layer. Topologies: x16 UP (E) or DN (L); x8x8 UP/UP (F), DN/DN (M), EP/UP (O), UP/DN (P);',
          'x4x4x4x4 UP (G) or DN (N); x4 DN (Q). The role is per port in a TLP Bypass IP (`port<k>_ftile_port_mode`). Absent in both roles: the EP-only rows, the Root Port rows, `app_err_*` ("not available or applicable for ... TLP Bypass mode", Tbl 5-13);',
          'Downstream has `app_init_rst_i` ("RP/BP"); `rx_st_tlp_abort_o` ("BP") is present and driven; `tl_cfg_*` is tied 0 in TLP Bypass mode.', '',
          '| mode | Upstream port | Downstream port |', '|---|---|---|']
    for m in BP_TOPOLOGIES:
        L.append(f"| `{m}` | {len(ports(m, roles=['up'] * len(BIF[m])))} ports | {len(ports(m, roles=['dn'] * len(BIF[m])))} ports |")
    L += ['', f"x8x8 mixed (`2x8`): UP/DN {len(ports('2x8', roles=['up', 'dn']))} ports, EP/UP {len(ports('2x8', roles=['ep', 'up']))} ports.", '',
          '## Hot plug interface (Root Port, `hot_plug_enabled`, Tbl 5-18)', '', '| port | dir | width | source | note |', '|---|---|---|---|---|'] + _rows('hp')
    L += ['', '## Byte parity ports (`parity_enabled`: Tbl 5-6, Tbl 5-8)', '',
          'One parity bit per byte of the data, header and prefix buses; `rx_par_err_o` / `tx_par_err_o` are one-cycle error pulses ("The IP core transmits TX TLP packets even when a parity error is detected"). `[I]` the bit is the XOR of the byte (even parity).', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if r['name'] in OPT_GROUPS['parity'] or r['name'] == 'p0_rx_st_tlp_abort_o':
            w = r['w'][0] if r['w'][0] == r['w'][1] else f"{r['w'][0]} (x8: {r['w'][1]})"
            L.append(f"| `{r['name']}` | {r['dir']} | {w} | {r['src']} | {r['note']} |")
    L += ['', '## SR-IOV ports (generated when the configuration enables SR-IOV: `"vf_count_pf<n>"` > 0)', '',
          'The VF error flag interface (Tbl 5-26). Tied 0 / not read by the shell (`[I]` the shell has no poisoned or aborted VF request path); the application may still use `p0_flr_*_vf*`, `rx_st_vf_*` and the `tx_st_hdr_i` VF fields.', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|'] + _rows('sr')
    L += ['', '## PHY reconfiguration interface (`phy_reconfig_enabled`, Tbl 5-22)', '',
          'Shared, optional ("You can enable the PHY reconfiguration interface from the Top Level Settings in the GUI"). The shell has no PHY: reads return 0, writes are accepted and ignored.', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if r['group'] == 'phyrc':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w'][0]} | {r['src']} | {r['note']} |")
    L += ['', '## Optional interfaces (documented; the `abort`, `parity` and `phyrc` groups and the CII are generated on request)', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if (r['flag'] in ('opt', 'cii')) and r['name'] not in OPT_GROUPS['parity'] and r['group'] != 'phyrc' and r['name'] != 'p0_rx_st_tlp_abort_o':
            w = r['w'][0] if r['w'][0] == r['w'][1] else f"{r['w'][0]} (x8: {r['w'][1]})"
            L.append(f"| `{r['name']}` | {r['dir']} | {w} | {r['src']} | {r['note'] if r['flag'] != 'cii' else 'with `cii_enabled`'} |")
    n16 = len(ports('x16')); n8 = len(ports('x8'))
    s16 = len(ports('x16', True)) - n16
    L += ['', f'{n16} default ports in x16 mode, {n8} in x8 mode (counts include the shared clock/reset/serial ports); SR-IOV adds {s16}.', '',
          '## Data and header formats (guide Avalon-ST TX/RX, Fig. 3-15 / 3-16)', '',
          '* Header bus per segment: 128 bits, the TLP header with **DW0 in bits [127:96]** ("The first byte of the header dword is located in the most significant byte of the dword"); a 3-DW header',
          '  occupies [127:32]; the content of [31:0] is **I** (the guide does not say).',
          '* Data bus per segment: 256 bits = 8 DWs; "The first byte of the data dword is located in the least significant byte of the dword on the data bus".',
          '* TLP prefix: 32 bits per segment, big endian (Fmt in [31:29], Type in [28:24]); all zero if there is no prefix (Tbl 5-6, 5-8).',
          '* TX header ID field: `tx_st_hdr_i[95:84]` = vf_num[11:0], `[83]` = vf_active, `[82:80]` = func_num[2:0] replace the Requester / Completer ID (Tbl 5-8). The IP supplies the bus / device number **I**.', '',
          '## tl_cfg multiplexing (guide Tbl 3-14), used by applications to build MSI/MSI-X writes', '',
          'There is no MSI/MSI-X request port: the application forms the MWr (Fig. 3-30) from `tl_cfg` addresses 0x06..0x0D and 0x1D (MSI address, mask, data, extended data), 0x0C bits [7:0] (MSI enable / size, MSI-X enable / function mask),',
          '0x00 (memory space enable, bus master enable, MPS, MRRS), 0x01 (bus and device number), 0x05 (link speed), 0x1C (link width, 6\'h10 = x16). `tl_cfg_func_o` steps through the enabled PFs (Fig. 3-39).', '']
    return '\n'.join(L) + '\n'


if __name__ == '__main__':
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
    if '--md' in sys.argv:
        open(os.path.join(root, 'docs', 'ref', 'intel_ftile_ports.md'), 'w').write(gen_ports_md())
    if '--json' in sys.argv:
        json.dump(ports_json(), open(os.path.join(root, 'docs', 'ref', 'intel_ftile_ports.json'), 'w'), indent=1)
    if '--check' in sys.argv:
        md = open(os.path.join(root, 'docs', 'ref', 'intel_ftile_ports.md')).read()
        if md != gen_ports_md():
            raise SystemExit('intel_ftile_ports.md is stale: run tools/ftile/ports.py --md')
    print(f'ports: x16 {len(ports("x16"))} x8 {len(ports("x8"))} (+{len(ports("x16", False, True)) - len(ports("x16"))} optional)')
