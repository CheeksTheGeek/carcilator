// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The foreign core of the Agilex 5 / Agilex 7 M-Series EMIF shells (crate agilex-emif: AXI4 front end, port monitor, DDR4: crates/ddr4-mig-carc AgxDdr4Mc
// (DFI 4.0 at 1:4 to the PHY shell ddr4_dfi_phy of rtl/ddr4_mig).
// The AXI4 pins are the widest of both families (awid 8, awlock 2, awuser 14); the generated shells connect the guide's widths (zero-extended inputs, truncated outputs).
`timescale 1ps/1ps
`include "ddr4_dfi.svh"

`define AGX_AXI_PORTS \
  input [7:0] s0_axi4_awid, input [31:0] s0_axi4_awaddr, input [7:0] s0_axi4_awlen, input [2:0] s0_axi4_awsize, input [1:0] s0_axi4_awburst, \
  input [1:0] s0_axi4_awlock, input [3:0] s0_axi4_awqos, input [13:0] s0_axi4_awuser, input s0_axi4_awvalid, output s0_axi4_awready, \
  input [255:0] s0_axi4_wdata, input [31:0] s0_axi4_wstrb, input s0_axi4_wlast, input s0_axi4_wvalid, output s0_axi4_wready, \
  input s0_axi4_bready, output [7:0] s0_axi4_bid, output [1:0] s0_axi4_bresp, output s0_axi4_bvalid, \
  input [7:0] s0_axi4_arid, input [31:0] s0_axi4_araddr, input [7:0] s0_axi4_arlen, input [2:0] s0_axi4_arsize, input [1:0] s0_axi4_arburst, \
  input [1:0] s0_axi4_arlock, input [3:0] s0_axi4_arqos, input [13:0] s0_axi4_aruser, input s0_axi4_arvalid, output s0_axi4_arready, \
  input s0_axi4_rready, output [255:0] s0_axi4_rdata, output [7:0] s0_axi4_rid, output s0_axi4_rlast, output [1:0] s0_axi4_rresp, output s0_axi4_rvalid, \
  output cal

(* carc_foreign = "ddr4_mig_carc::AgxDdr4Mc", carc_clock = "ui_clk" *)
module agilex_ddr4_mc #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 8, parameter int ECC = 0, parameter int DM = 1, parameter int RESET_PS = 2000000, parameter int CKE_PS = 2000000,
  parameter int NEG = 0, parameter int ZQ_EVERY = 3, parameter int RANKS = 1, parameter int FAMILY = 5, parameter int NARROW = 1
) (
  input ui_clk, input sys_rst,
  `AGX_AXI_PORTS,
  `DFI_P2C(input), `DFI_C2P(output)
);
endmodule

