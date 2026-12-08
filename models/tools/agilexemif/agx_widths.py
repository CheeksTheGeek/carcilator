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
