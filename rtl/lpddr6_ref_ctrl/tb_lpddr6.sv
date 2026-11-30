// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E-LPDDR6 testbench: one LPDDR6 die (lpddr6_comp, the foreign device model) and one reference controller per sub-channel (lpddr6_ctrl, different
// seeds: the two sub-channels run independent traffic). Prints
//   LPDDR6: PASS (<n> beats checked, 0 mismatches)   or   LPDDR6: FAIL ...
// and the device prints `LPDDR6 VIOLATIONS: <n>` when the simulation ends. `NEG` (parameter or +NEG=<n>) applies the one-step violation n to
// sub-channel 0 (see tools/lpddr6/run_all.sh).
`timescale 1ps/1ps
module tb;
`include "lpddr6_params.svh"
  parameter int NTXN = 120;
  parameter int NEG = 0;
  parameter int SEED = 1;
  parameter int RESET_PS = 20000;
  parameter int SR_EVERY = 5;
  parameter int PD_EVERY = 7;
  localparam int UI = P_TCK_PS / 4;

  logic ck = 0;
  initial forever #(2 * UI) ck = ~ck;
  logic reset_n = 0, go = 0;
  initial begin #(RESET_PS); reset_n = 1; #(RESET_PS); go = 1; end

  logic [1:0] cs, wck;
  logic [7:0] ca;
  wire [23:0] dq;
  wire [1:0] rdqs_t, rdqs_c;
  wire alert;
  logic [1:0] dn;
  int ne [2], nc [2];
  int neg_arg;
  int ntxn_arg;

  lpddr6_ctrl #(.SC(0), .SEED(SEED), .NTXN(NTXN), .NEG(NEG), .SR_EVERY(SR_EVERY), .PD_EVERY(PD_EVERY)) c0 (
    .ck(ck), .go(go), .cs(cs[0]), .ca(ca[3:0]), .wck(wck[0]), .dq(dq[11:0]), .done(dn[0]), .n_checked(nc[0]), .n_errors(ne[0]));
  lpddr6_ctrl #(.SC(1), .SEED(SEED + 7), .NTXN(NTXN), .NEG(0), .SR_EVERY(SR_EVERY + 2), .PD_EVERY(PD_EVERY + 3)) c1 (
    .ck(ck), .go(go), .cs(cs[1]), .ca(ca[7:4]), .wck(wck[1]), .dq(dq[23:12]), .done(dn[1]), .n_checked(nc[1]), .n_errors(ne[1]));

  lpddr6_comp #(.DENSITY_GB(P_DENSITY), .TCK_PS(P_TCK_PS), .TIME_UNIT_FS(1000), .FAST_RESET_PS(10000), .FAST_CS_PS(10000)) dut (
    .CK_t({2{ck}}), .CK_c({2{~ck}}), .CS(cs), .CA(ca), .WCK_t(wck), .WCK_c(~wck), .DQ(dq), .RDQS_t(rdqs_t), .RDQS_c(rdqs_c),
    .RESET_n(reset_n), .ALERT(alert));

  initial begin
    wait (dn == 2'b11);
    #(100 * P_TCK_PS);
    if (ne[0] == 0 && ne[1] == 0 && nc[0] > 0 && nc[1] > 0) $display("LPDDR6: PASS (%0d + %0d beats checked, 0 mismatches)", nc[0], nc[1]);
    else $display("LPDDR6: FAIL (%0d + %0d beats checked, %0d + %0d mismatches)", nc[0], nc[1], ne[0], ne[1]);
    $finish;
  end
  // watchdog: 40 ms of simulated time
  initial begin #(40000000000); $display("LPDDR6: FAIL (timeout)"); $finish; end
endmodule
