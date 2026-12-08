// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The foreign core of the Agilex 5 / Agilex 7 M-Series EMIF shells (crate agilex-emif: AXI4 front end, port monitor, LPDDR4: crates/lpddr4-mc-carc AgxLpddr4Core
// (DFI 4.0 / 5.2 LPDDR4 link to the PHY module dfi_phy (MEM 3) of rtl/dfi_ref, x16, a 32-byte beat = one BL16 burst).
// The AXI4 pins are the widest of both families (awid 8, awlock 2, awuser 14); the generated shells connect the guide's widths (zero-extended inputs, truncated outputs).
`timescale 1ps/1ps

`define AGX_AXI_PORTS \
  input [7:0] s0_axi4_awid, input [31:0] s0_axi4_awaddr, input [7:0] s0_axi4_awlen, input [2:0] s0_axi4_awsize, input [1:0] s0_axi4_awburst, \
  input [1:0] s0_axi4_awlock, input [3:0] s0_axi4_awqos, input [13:0] s0_axi4_awuser, input s0_axi4_awvalid, output s0_axi4_awready, \
  input [255:0] s0_axi4_wdata, input [31:0] s0_axi4_wstrb, input s0_axi4_wlast, input s0_axi4_wvalid, output s0_axi4_wready, \
  input s0_axi4_bready, output [7:0] s0_axi4_bid, output [1:0] s0_axi4_bresp, output s0_axi4_bvalid, \
  input [7:0] s0_axi4_arid, input [31:0] s0_axi4_araddr, input [7:0] s0_axi4_arlen, input [2:0] s0_axi4_arsize, input [1:0] s0_axi4_arburst, \
  input [1:0] s0_axi4_arlock, input [3:0] s0_axi4_arqos, input [13:0] s0_axi4_aruser, input s0_axi4_arvalid, output s0_axi4_arready, \
  input s0_axi4_rready, output [255:0] s0_axi4_rdata, output [7:0] s0_axi4_rid, output s0_axi4_rlast, output [1:0] s0_axi4_rresp, output s0_axi4_rvalid, \
  output cal

(* carc_foreign = "lpddr4_mc_carc::AgxLpddr4Core", carc_clock = "clk" *)
module agilex_lpddr4_mc #(
  parameter int RATE = 3200, parameter int DENSITY = 8, parameter int TCK_PS = 625, parameter int R = 2, parameter int DW = 32,
  parameter int FAMILY = 5, parameter int NARROW = 1, parameter int DFI_PS = 1250
) (
  input clk,
  output dfi_init_start,
  output [3:0] dfi_reset_n,
  output [3:0] dfi_cke,
  output [2:0] dfi_cmd_freq_ratio,
  output [2:0] dfi_data_freq_ratio,
  output [7:0] dfi_cs,
  output [55:0] dfi_cmdaddr,
  output [3:0] dfi_wrdata_en,
  output [7:0] dfi_wrdata_cs,
  output [3:0] dfi_rddata_en,
  output [7:0] dfi_rddata_cs,
  output [4*DW-1:0] dfi_wrdata,
  output dfi_phyupd_ack,
  input dfi_init_complete,
  input [3:0] dfi_rddata_valid,
  input [4*DW-1:0] dfi_rddata,
  input dfi_phyupd_req,
  `AGX_AXI_PORTS,
  output mc_init_done
);
endmodule
