// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// One sub-channel of a CUDIMM at the pins: the DDR5 reference controller (MODSYNC = 1) drives the command / address and the data lines of one
// x8 DRAM component of crates/ddr5 directly (a UDIMM has no RCD), the DRAM's clock is the CKD's QCK output (the foreign DDR5CKD01 model),
// RESET_n and the CS_n of the reset exit belong to the module testbench (`cs_force_low`, `reset_n_dram`).
`timescale 1ps/1ps

module mod_chan_cu #(
  parameter int CH = 0,
  parameter int SEED = 1,
  parameter int NTXN = 200,
  parameter int MAXCYC = 40000000
) (
  input  logic ck,
  input  logic qck,                  // the CKD's output clock for this sub-channel (may be unknown while the PLL settles)
  input  logic reset_n_dram,
  input  logic cs_force_low,
  output int sync_req, input int sync_go,
  output logic done, output int n_reads, n_writes, n_fail, n_refs
);
`include "ddr5_params.svh"
  wire c_reset_n, cs_n;
  wire [13:0] ca;
  wire [15:0] c_dq_o, c_dm_o;
  wire c_dq_oe, c_dqs_o, c_dqs_oe, c_dm_oe;
  int n_tests, n_checks, n_det_exp, n_pd, n_sr;
  wire [15:0] dq_i;
  wire dqs_i;
  wire [5:0] odt_dbg;

  ddr5_ctrl #(.NTXN(NTXN), .SEED(SEED), .PD_EVERY(0), .SR_EVERY(0), .NEG(0), .FGR(0), .TESTMASK(0), .MAXCYC(MAXCYC), .MODSYNC(1), .SEED_ADD(CH * 1000)) ctrl (
    .ck(ck), .reset_n(c_reset_n), .cs_n(cs_n), .ca(ca), .dq_o(c_dq_o), .dq_oe(c_dq_oe), .dqs_o(c_dqs_o), .dqs_oe(c_dqs_oe),
    .dm_o(c_dm_o), .dm_oe(c_dm_oe), .dq_i(dq_i), .dqs_i(dqs_i), .odt_i(odt_dbg), .done(done),
    .n_reads(n_reads), .n_writes(n_writes), .n_refs(n_refs), .n_tests(n_tests), .n_checks(n_checks), .n_fail(n_fail),
    .n_det_exp(n_det_exp), .n_pd(n_pd), .n_sr(n_sr), .sync_req(sync_req), .sync_go(sync_go));

  wire [P_DQ_BITS-1:0] dq;
  wire dqs_t, dqs_c, dm, alert_n;
  assign dq = c_dq_oe ? c_dq_o[P_DQ_BITS-1:0] : {P_DQ_BITS{1'bz}};
  assign dqs_t = c_dqs_oe ? c_dqs_o : 1'bz;
  assign dqs_c = c_dqs_oe ? ~c_dqs_o : 1'bz;
  assign dm = c_dm_oe ? c_dm_o[0] : 1'bz;
  assign alert_n = 1'bz;
  assign dq_i = {{(16 - P_DQ_BITS){1'b0}}, dq};
  assign dqs_i = dqs_t;

  ddr5_comp dut (.CK_t(qck), .CK_c(~qck), .CS_n(cs_force_low ? 1'b0 : cs_n), .CA(ca), .RESET_n(reset_n_dram), .TEN(1'b0), .DQ(dq),
                 .DQS_t(dqs_t), .DQS_c(dqs_c), .DM_n(dm), .ALERT_n(alert_n), .ODT_DBG(odt_dbg));
endmodule
