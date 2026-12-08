// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// DDR5 memory controller core (crates/ddr5-mc) as a Carcilator foreign module (crates/ddr5-mc-carc). The DFI side drives the PHY module of
// rtl/dfi_ref/dfi_phy.sv (outputs = the PHY's inputs, inputs = the PHY's outputs; same names). The user side is a pulse request port:
//   req_valid for ONE clock with the request; the clock after, exactly one of req_ack (queued) or req_nak (the bank queue is full: send it again) is high.
//   rsp_valid (one clock per response, in completion order): rsp_id, rsp_write (write acknowledge), rsp_rdata (16 UIs of 16 bits, UI 0 in the low bits).
// Outputs change after the clock edge like registers. Plusargs: +MCFAULT=<fault> (the knobs of ddr5_mc::Fault: short:<lim>, bg:<lim>, refskip:<n>,
// refburst:<at>:<extra>), +MC_QUIET. Device parameters as dfi_phy.sv; REFSB 1 = same-bank refresh in fine granularity mode.
`timescale 1ps/1ps
(* carc_foreign = "ddr5_mc_carc::Ddr5McCore", carc_clock = "clk" *)
module ddr5_mc_core #(
  parameter int WIDTH = 8, parameter int DENSITY_GB = 16, parameter int GRADE = 4800, parameter int BIN = 66, parameter int DW = 32,
  parameter int REFSB = 0, parameter int MAX_POSTPONE = 2, parameter int RFM = 1
) (
  input clk,
  // ---- DFI controller side (drives the PHY module)
  output dfi_init_start,
  output [2:0] dfi_cmd_freq_ratio,
  output [2:0] dfi_data_freq_ratio,
  output [7:0] dfi_cs,
  output [55:0] dfi_cmdaddr,
  output [3:0] dfi_wrdata_en,
  output [7:0] dfi_wrdata_cs,
  output [3:0] dfi_rddata_en,
  output [7:0] dfi_rddata_cs,
  output [3:0] dfi_wck_en,
  output [7:0] dfi_wck_cs,
  output [7:0] dfi_wck_toggle,
  output [4*DW-1:0] dfi_wrdata,
  output dfi_ctrlupd_req,
  output dfi_phyupd_ack,
  output dfi_lp_ctrl_req,
  output [4:0] dfi_lp_ctrl_wakeup,
  output dfi_lp_data_req,
  output [4:0] dfi_lp_data_wakeup,
  input dfi_init_complete,
  input [3:0] dfi_rddata_valid,
  input [4*DW-1:0] dfi_rddata,
  input dfi_ctrlupd_ack,
  input dfi_phyupd_req,
  input dfi_lp_ctrl_ack,
  input dfi_lp_data_ack,
  // ---- user side
  input req_valid,
  input req_write,
  input [2:0] req_bg,
  input [1:0] req_ba,
  input [17:0] req_row,
  input [10:0] req_col,
  input [15:0] req_id,
  input [255:0] req_wdata,
  output req_ack,
  output req_nak,
  output rsp_valid,
  output rsp_write,
  output [15:0] rsp_id,
  output [255:0] rsp_rdata,
  output mc_init_done
);
endmodule
