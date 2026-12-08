// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The foreign core of the Versal Soft DDR4 shell (crate ddr4-mig-carc, versal.rs over crates/versal-ddr4): AXI4 slave, AXI4-Lite ECC control port,
// interrupt, controller, DFI. The DFI PHY shell `ddr4_dfi_phy` is rtl/ddr4_mig/ddr4_mig_cores.sv.
`timescale 1ps/1ps
`include "ddr4_dfi.svh"

(* carc_foreign = "ddr4_mig_carc::VersalMc", carc_clock = "ui_clk" *)
module versal_ddr4_mc #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 9, parameter int ECC = 1, parameter int DM = 0, parameter int RESET_PS = 2000000, parameter int CKE_PS = 2000000,
  parameter int NEG = 0, parameter int ZQ_EVERY = 3, parameter int RANKS = 1, parameter int ONOFF_RESET = 1, parameter int ECC_TEST = 1
) (
  input ui_clk, input sys_rst,
  input [3:0] s_axi_awid, input [31:0] s_axi_awaddr, input [7:0] s_axi_awlen, input [2:0] s_axi_awsize, input [1:0] s_axi_awburst,
  input s_axi_awvalid, output s_axi_awready,
  input [511:0] s_axi_wdata, input [63:0] s_axi_wstrb, input s_axi_wlast, input s_axi_wvalid, output s_axi_wready,
  input s_axi_bready, output [3:0] s_axi_bid, output [1:0] s_axi_bresp, output s_axi_bvalid,
  input [3:0] s_axi_arid, input [31:0] s_axi_araddr, input [7:0] s_axi_arlen, input [2:0] s_axi_arsize, input [1:0] s_axi_arburst,
  input s_axi_arvalid, output s_axi_arready,
  input s_axi_rready, output s_axi_rlast, output s_axi_rvalid, output [1:0] s_axi_rresp, output [3:0] s_axi_rid,
  output [511:0] s_axi_rdata,
  input [31:0] s_axi_ctrl_awaddr, input s_axi_ctrl_awvalid, output s_axi_ctrl_awready,
  input [31:0] s_axi_ctrl_wdata, input s_axi_ctrl_wvalid, output s_axi_ctrl_wready,
  output s_axi_ctrl_bvalid, output [1:0] s_axi_ctrl_bresp, input s_axi_ctrl_bready,
  input [31:0] s_axi_ctrl_araddr, input s_axi_ctrl_arvalid, output s_axi_ctrl_arready,
  output [31:0] s_axi_ctrl_rdata, output [1:0] s_axi_ctrl_rresp, output s_axi_ctrl_rvalid, input s_axi_ctrl_rready,
  output interrupt,
  output init_calib_complete,
  `DFI_P2C(input), `DFI_C2P(output)
);
endmodule
