// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// LPDDR4 memory controller core (crates/lpddr4-mc) as a Carcilator foreign module (crates/lpddr4-mc-carc). The DFI side drives the LPDDR4 PHY module of
// rtl/dfi_ref/dfi_phy.sv (MEM 3; outputs = the PHY's inputs, inputs = the PHY's outputs; same names; DFI 4.0 / 5.2: dfi_reset_n / dfi_cke per phase). The user side is a pulse request port:
//   req_valid for ONE clock with the request; the clock after, exactly one of req_ack (queued) or req_nak (the bank queue is full: send it again) is high.
//   rsp_valid (one clock per response, in completion order): rsp_id, rsp_write (write acknowledge), rsp_rdata (16 beats of 16 bits, beat 0 in the low bits).
// Outputs change after the clock edge like registers. Plusargs: +MCFAULT=<fault> (the knobs of lpddr4_mc::Fault: short:<lim>, actgap, mrwgap, refskip:<n>,
// refburst:<at>:<extra>, refopen, rdclosed, actopen, pbrepeat, mrreserved, mrband, rfu, initearly), +MC_QUIET. REFPB 1 = per-bank refresh, AUTOPRE 1 = auto-precharge pages.
`timescale 1ps/1ps
(* carc_foreign = "lpddr4_mc_carc::Lpddr4McCore", carc_clock = "clk" *)
module lpddr4_mc_core #(
  parameter int RATE = 3200, parameter int DENSITY = 8, parameter int TCK_PS = 625, parameter int R = 2, parameter int DW = 32,
  parameter int REFPB = 0, parameter int MAX_POSTPONE = 2, parameter int PB_BATCH = 1, parameter int AUTOPRE = 0
) (
  input clk,
  // ---- DFI controller side (drives the PHY module)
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
  // ---- user side
  input req_valid,
  input req_write,
  input [3:0] req_bank,
  input [17:0] req_row,
  input [5:0] req_col,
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
