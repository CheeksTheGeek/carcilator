# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Port widths of the Agilex 5 (UG-817467) and Agilex 7 M-Series (UG-772538) EMIF shells. The guides' interface tables give names and directions only; a width is
therefore from the guide's text where it has one (cited) and "defined here" otherwise. Shared by gen_shell.py and check_ports.py (names and directions come from
docs/ref/memshell/<family>-emif-ports.json in both)."""

# AXI4 channel signal -> width, per family. Citations: 256-bit data (Agilex 5 Table 13 / text 'for a 256-bit AXI data bus'; M-Series Table 31 awsize: 'AXI port is 256 bits'),
# awlen 8 (Table 31: 0..255), awsize 3, awburst 2 (Table 31: 'b00..'b11), awlock 2 on the M-Series (Table 31: 'This 2-bit signal') and 1 (AXI4) on Agilex 5,
# awqos 4 (AXI4), awprot 2 on the M-Series (Table 31: 'This 2-bit signal', 'b00..'b11) and 3 (AXI4) on Agilex 5, awuser / aruser 14 (Table 31: awuser [13:2] 'Not connected',
# aruser [13:1]; Agilex 5 defined here: same), ID: 7 bits on the Agilex 5 primary controller (Table 12: 'up to 7-bit of ARID/AWID'), 8 on the M-Series (defined here),
# address 32 (defined here), wuser / ruser 64 (M-Series Table 31: 'x40/x72 lockstep', defined here).
def axi(family):
    idw = 7 if family == 'agilex5' else 8
    m = family == 'agilex7m'
    return {'awaddr': 32, 'awburst': 2, 'awid': idw, 'awlen': 8, 'awlock': 2 if m else 1, 'awqos': 4, 'awsize': 3, 'awvalid': 1, 'awuser': 14, 'awprot': 2 if m else 3, 'awready': 1,
            'araddr': 32, 'arburst': 2, 'arid': idw, 'arlen': 8, 'arlock': 2 if m else 1, 'arqos': 4, 'arsize': 3, 'arvalid': 1, 'aruser': 14, 'arprot': 2 if m else 3, 'arready': 1,
            'wdata': 256, 'wstrb': 32, 'wlast': 1, 'wvalid': 1, 'wready': 1, 'wuser': 64, 'bready': 1, 'bid': idw, 'bresp': 2, 'bvalid': 1,
            'rready': 1, 'rdata': 256, 'rid': idw, 'rlast': 1, 'rresp': 2, 'rvalid': 1, 'ruser': 64}


# DRAM-side pins. DDR4: x64 (ddr4-dfi has 8 or 9 byte lanes only; the guide's 256-bit port is an x32 channel: defined here, see crates/agilex-emif/src/lib.rs).
DDR4_MEM = {'cke': 1, 'odt': 1, 'cs_n': 1, 'a': 17, 'ba': 2, 'bg': 2, 'act_n': 1, 'par': 1, 'dq': 64, 'dqs_t': 8, 'dqs_c': 8, 'alert_n': 1, 'ck_t': 1, 'ck_c': 1, 'reset_n': 1,
            'c': 1, 'dbi_n': 8}
# DDR5: x16 devices (one BL16 burst = one 256-bit beat). The device model sits behind the DFI inside the PHY module, so these pins are not driven by a device model.
DDR5_MEM = {'cs_n': 1, 'ca': 7, 'dq': 16, 'dqs_t': 2, 'dqs_c': 2, 'alert_n': 1, 'ck_t': 1, 'ck_c': 1, 'reset_n': 1, 'par': 1, 'dm_n': 2, 'lbd': 1, 'lbs': 1}

# LPDDR5: one x16 channel per memory port (mem_N_* on Agilex 5, four channels; mem_* on the M-Series, one): CA 7 (JESD209-5C), DQ 16, two bytes so two RDQS / DMI / WCK
# pairs, one CK pair, one chip select (the guides' tables give names only: defined here). The device model sits behind the DFI inside the PHY module.
LPDDR5_MEM = {'cs': 1, 'ca': 7, 'dq': 16, 'rdqs_t': 2, 'rdqs_c': 2, 'dmi': 2, 'wck_t': 2, 'wck_c': 2, 'ck_t': 1, 'ck_c': 1, 'reset_n': 1}
# LPDDR4 (Agilex 5 only, four x16 channels, mem_N_*): CA 6 (SDR CA bus, JESD209-4E), CKE per channel (the guide lists mem_N_cke), DQ 16, two bytes so two DQS / DMI pairs, one CK pair,
# one chip select (the guides' tables give names only: defined here). The device model sits behind the DFI inside the PHY module.
LPDDR4_MEM = {'cs': 1, 'ca': 6, 'cke': 1, 'dq': 16, 'dqs_t': 2, 'dqs_c': 2, 'dmi': 2, 'ck_t': 1, 'ck_c': 1, 'reset_n': 1}
MEM_W = {'DDR4': DDR4_MEM, 'DDR5': DDR5_MEM, 'LPDDR5': LPDDR5_MEM, 'LPDDR4': LPDDR4_MEM}

# Ports the shell has that the guide's table does not list (name, dir, width): the DDR4 data mask / DBI pin, which the Agilex 5 table lacks, is needed to reach
# the DRAM component models on the composed path.
EXTRA = {('agilex5', 'DDR4'): [('mem_0_dm_dbi_n', 'inout', 8)]}

# ---- Agilex 7 F-Series / I-Series (UG-683216, DDR4 section, Tables 14-38). The guide's tables give names and directions only. Widths here are "defined here" unless a
# note cites the guide: the Avalon-MM user port is a 256-bit word port (x64 DQ = 64 x 4 bits per half-rate user clock; the guide supports 16/32/64-bit data widths, 'Data
# width (without ECC)'), word addresses of 27 bits (4 GiB of 4 Gb x8 components / 32 bytes), amm_burstcount 7 bits (Table 9 'Burst adapter': burst lengths of 1-127),
# amm_byteenable 32 (one per byte lane). Every other port: the width an interface of that kind has at half rate with two phases (AFI) or a minimal register interface
# (MMR, calbus, HPS). FI_W is STRICT: gen_shell.py / check_ports.py fail on a port that has no entry here (no silent width 1).
FI_W = {
    'local_reset_req': 1, 'local_reset_done': 1, 'pll_ref_clk': 1, 'pll_locked': 1, 'ac_parity_err': 1, 'oct_rzqin': 1,
    'mem_ck': 1, 'mem_ck_n': 1, 'mem_a': 17, 'mem_ba': 2, 'mem_bg': 2, 'mem_cke': 1, 'mem_cs_n': 1, 'mem_odt': 1, 'mem_reset_n': 1, 'mem_act_n': 1, 'mem_par': 1,
    'mem_dq': 64, 'mem_dbi_n': 8, 'mem_dqs': 8, 'mem_dqs_n': 8, 'mem_alert_n': 1,
    'local_cal_success': 1, 'local_cal_fail': 1, 'afi_reset_n': 1, 'afi_clk': 1, 'afi_half_clk': 1, 'afi_cal_success': 1, 'afi_cal_fail': 1, 'afi_cal_req': 1,
    'afi_rlat': 6, 'afi_wlat': 6, 'afi_addr': 34, 'afi_ba': 4, 'afi_bg': 4, 'afi_cke': 2, 'afi_cs_n': 2, 'afi_odt': 2, 'afi_rst_n': 2, 'afi_act_n': 2, 'afi_par': 2,
    'afi_dm_n': 32, 'afi_dqs_burst': 8, 'afi_wdata_valid': 8, 'afi_wdata': 256, 'afi_rdata_en_full': 4, 'afi_rdata': 256, 'afi_rdata_valid': 4, 'afi_rrank': 1, 'afi_wrank': 1,
    'emif_usr_reset_n': 1, 'emif_usr_clk': 1,
    'amm_ready': 1, 'amm_read': 1, 'amm_write': 1, 'amm_address': 27, 'amm_readdata': 256, 'amm_writedata': 256, 'amm_burstcount': 7, 'amm_byteenable': 32,
    'amm_beginbursttransfer': 1, 'amm_readdatavalid': 1, 'amm_early_ready': 1,
    'ctrl_auto_precharge_req': 1, 'ctrl_user_priority_hi': 1, 'ctrl_ecc_user_interrupt': 1, 'ctrl_ecc_readdataerror': 1, 'ctrl_ecc_sts_intr': 1, 'ctrl_ecc_sts_sbe_error': 1,
    'ctrl_ecc_sts_dbe_error': 1, 'ctrl_ecc_sts_corr_dropped': 1, 'ctrl_ecc_sts_sbe_count': 8, 'ctrl_ecc_sts_dbe_count': 8, 'ctrl_ecc_sts_corr_dropped_count': 8,
    'ctrl_ecc_sts_err_addr': 27, 'ctrl_ecc_sts_corr_dropped_addr': 27,
    'mmr_slave_waitrequest': 1, 'mmr_slave_read': 1, 'mmr_slave_write': 1, 'mmr_slave_address': 10, 'mmr_slave_readdata': 32, 'mmr_slave_writedata': 32,
    'mmr_slave_burstcount': 4, 'mmr_slave_beginbursttransfer': 1, 'mmr_slave_readdatavalid': 1,
    'hps_to_emif': 1, 'emif_to_hps': 1, 'hps_to_emif_gp': 2, 'emif_to_hps_gp': 1,
    'calbus_read': 1, 'calbus_write': 1, 'calbus_address': 20, 'calbus_wdata': 32, 'calbus_rdata': 32, 'calbus_seq_param_tbl': 32, 'calbus_clk': 1,
}


def fi_width(name):
    if name not in FI_W:
        raise SystemExit(f'agx_widths.FI_W has no width for Agilex 7 F/I-Series port `{name}`')
    return FI_W[name]
