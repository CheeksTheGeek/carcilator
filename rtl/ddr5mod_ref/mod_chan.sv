// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// One sub-channel of an RDIMM at the pins: the DDR5 reference controller (rtl/ddr5_ref_ctrl/ddr5_ctrl.sv, MODSYNC = 1) drives the RCD's host
// pins for this sub-channel (its 14-bit command frames become the two 7-bit DCA samples of a DDR host cycle, DPAR even parity), and one x8
// DRAM component (the foreign ddr5_comp of crates/ddr5, rank 0) is fed from the RCD's delayed QCA / QCS / QRST_n outputs and a DCK delayed by the
// same tPDM. The data lines go from the controller to the DRAM and back with the delays of the module link:
//   command:  host cycle c (DCS_n low) -> RCD launches QCA / QCS half a clock later -> the DRAM samples it at its clock edge one cycle after c
//             (DRAM clock = DCK delayed by tPDM), so a command reaches the DRAM 1 clock + tPDM after the controller issued it;
//   write:    the controller drives WL + 1 clocks after the command (ddr5_params write adder 1), DQ / DQS reach the DRAM tPDM later;
//   read:     the DRAM answers RL after the command it saw; the return path adds K * tCK - tPDM (K = ceil(tPDM / tCK)) so that the controller
//             samples RL + 1 + K clocks after its command (ddr5_params read adder 1 + K).
`timescale 1ps/1ps

module mod_chan #(
  parameter int CH = 0,
  parameter int SEED = 1,
  parameter int NTXN = 200,
  parameter int MAXCYC = 40000000
) (
  input  logic ck,
  input  logic [31:0] dly,           // the RCD's output delay (tPDM, ps)
  input  logic [13:0] qca_d, input logic qcs_n_d, input logic qrst_n_d,   // the RCD's delayed outputs for this sub-channel (rank 0, A copy)
  output logic [1:0] dcs_n, output logic [6:0] dca, output logic dpar,
  output int sync_req, input int sync_go,
  output logic done, output int n_reads, n_writes, n_fail, n_refs
);
`include "ddr5_params.svh"
  localparam int TCK = P_TCK_PS;
  wire [31:0] d_ps = (^dly === 1'bx) ? 32'd0 : dly;

  wire c_reset_n, cs_n;
  wire [13:0] ca;
  wire [15:0] c_dq_o, c_dm_o;
  wire c_dq_oe, c_dqs_o, c_dqs_oe, c_dm_oe;
  int n_tests, n_checks, n_det_exp, n_pd, n_sr;
  wire [15:0] dq_i;
  wire dqs_i;
  wire [5:0] odt_dbg;

  // ---------------------------------------------------------------- controller -> RCD (DDR host mode)
  assign dcs_n = {1'b1, cs_n};
  logic [6:0] dca_r = 7'h7f;
  always @(ca or cs_n) dca_r = ca[6:0];                    // the first UI: stable from a quarter clock before the rising edge
  // the second UI: from a quarter clock after the rising edge; the first UI of the next cycle again 1 ps after the controller's own update
  // (it changes `ca` three quarters of a clock after the edge), so a frame held for several cycles (multi-cycle commands) is repeated
  always @(posedge ck) begin #(TCK / 4); dca_r = ca[13:7]; #(TCK / 2 + 1); dca_r = ca[6:0]; end
  assign dca = dca_r;
  assign dpar = ^dca_r;

  ddr5_ctrl #(.NTXN(NTXN), .SEED(SEED), .PD_EVERY(0), .SR_EVERY(0), .NEG(0), .FGR(0), .TESTMASK(0), .MAXCYC(MAXCYC), .MODSYNC(1), .SEED_ADD(CH * 1000)) ctrl (
    .ck(ck), .reset_n(c_reset_n), .cs_n(cs_n), .ca(ca), .dq_o(c_dq_o), .dq_oe(c_dq_oe), .dqs_o(c_dqs_o), .dqs_oe(c_dqs_oe),
    .dm_o(c_dm_o), .dm_oe(c_dm_oe), .dq_i(dq_i), .dqs_i(dqs_i), .odt_i(odt_dbg), .done(done),
    .n_reads(n_reads), .n_writes(n_writes), .n_refs(n_refs), .n_tests(n_tests), .n_checks(n_checks), .n_fail(n_fail),
    .n_det_exp(n_det_exp), .n_pd(n_pd), .n_sr(n_sr), .sync_req(sync_req), .sync_go(sync_go));

  // ---------------------------------------------------------------- DRAM clock: DCK delayed by tPDM
  logic ck_d = 1'b0;
  always @(ck) ck_d <= #(d_ps) ck;

  // +MODTRACE: the first cycles of the controller's and the DRAM's command pins (debugging)
  logic trace = 1'b0;
  int ntr_h = 0, ntr_d = 0;
  initial trace = $test$plusargs("MODTRACE");
  always @(posedge ck) if (trace && CH == 0 && sync_go >= 1 && ntr_h < 160 && (cs_n === 1'b0 || dcs_n[0] === 1'b0)) begin ntr_h++; $display("TR host %0t cs=%b ca=%h dcs=%b dca=%h", $time, cs_n, ca, dcs_n, dca_r); end
  always @(posedge ck_d) if (trace && CH == 0 && sync_go >= 1 && ntr_d < 160 && qcs_n_d !== 1'b1) begin ntr_d++; $display("TR dram %0t cs=%b ca=%h", $time, qcs_n_d, qca_d); end

  // ---------------------------------------------------------------- write path (controller -> DRAM): transport delay tPDM
  logic [P_DQ_BITS-1:0] w_dq = '0;
  logic w_dq_oe = 1'b0, w_dqs = 1'b0, w_dqs_oe = 1'b0, w_dm = 1'b1, w_dm_oe = 1'b0;
  always @(c_dq_o or c_dq_oe) begin w_dq <= #(d_ps) c_dq_o[P_DQ_BITS-1:0]; w_dq_oe <= #(d_ps) c_dq_oe; end
  always @(c_dqs_o or c_dqs_oe) begin w_dqs <= #(d_ps) c_dqs_o; w_dqs_oe <= #(d_ps) c_dqs_oe; end
  always @(c_dm_o or c_dm_oe) begin w_dm <= #(d_ps) c_dm_o[0]; w_dm_oe <= #(d_ps) c_dm_oe; end

  wire [P_DQ_BITS-1:0] dq;
  wire dqs_t, dqs_c, dm, alert_n;
  assign dq = w_dq_oe ? w_dq : {P_DQ_BITS{1'bz}};
  assign dqs_t = w_dqs_oe ? w_dqs : 1'bz;
  assign dqs_c = w_dqs_oe ? ~w_dqs : 1'bz;
  assign dm = w_dm_oe ? w_dm : 1'bz;
  assign alert_n = 1'bz;

  ddr5_comp dut (.CK_t(ck_d), .CK_c(~ck_d), .CS_n(qcs_n_d), .CA(qca_d), .RESET_n(qrst_n_d), .TEN(1'b0), .DQ(dq),
                 .DQS_t(dqs_t), .DQS_c(dqs_c), .DM_n(dm), .ALERT_n(alert_n), .ODT_DBG(odt_dbg));

  // ---------------------------------------------------------------- read path (DRAM -> controller): K * tCK - tPDM, K = ceil(tPDM / tCK)
  wire [31:0] k_ck = (d_ps + TCK - 1) / TCK;
  wire [31:0] r_ps = k_ck * TCK - d_ps;
  logic [P_DQ_BITS-1:0] r_dq = '0;
  logic r_dqs = 1'b0;
  always @(dq) r_dq <= #(r_ps) dq;
  always @(dqs_t) r_dqs <= #(r_ps) dqs_t;
  assign dq_i = {{(16 - P_DQ_BITS){1'b0}}, r_dq};
  assign dqs_i = r_dqs;
endmodule
