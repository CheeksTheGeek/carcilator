// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The foreign core of the Agilex 7 F-Series / I-Series EMIF shell (crate agilex-emif: Avalon-MM front end avl_front, port monitor avl_chk; DDR4: crates/ddr4-mig-carc
// AgxFiDdr4Mc) behind DFI 4.0 at 1:4 to the PHY shell ddr4_dfi_phy of rtl/ddr4_mig. The Avalon pins have the widths of UG-683216 Table 28 as the shell declares them
// (tools/agilexemif/agx_widths.py FI_W): 27-bit word address, 256-bit data, 7-bit burstcount, 32 byte enables.
`timescale 1ps/1ps
`include "ddr4_dfi.svh"

(* carc_foreign = "ddr4_mig_carc::AgxFiDdr4Mc", carc_clock = "ui_clk" *)
module agilex_fi_ddr4_mc #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 8, parameter int ECC = 0, parameter int DM = 1, parameter int RESET_PS = 2000000, parameter int CKE_PS = 2000000,
  parameter int NEG = 0, parameter int ZQ_EVERY = 3, parameter int RANKS = 1, parameter int DATA_MASK = 1
) (
  input ui_clk, input sys_rst, output cal, output cal_fail,
  input amm_read, input amm_write, input [26:0] amm_address, input [255:0] amm_writedata, input [6:0] amm_burstcount, input [31:0] amm_byteenable,
  input amm_beginbursttransfer, output amm_ready, output [255:0] amm_readdata, output amm_readdatavalid, output amm_early_ready,
  `DFI_P2C(input), `DFI_C2P(output)
);
endmodule
