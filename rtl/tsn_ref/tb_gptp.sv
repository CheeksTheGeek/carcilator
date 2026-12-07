// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-TSN gPTP link testbench: two reference time-aware system ports (tsn_gptp.sv: ROLE 0 the port under test and grandmaster, ROLE 1 its peer with a frequency error of PEER_PPM ppm
// and a time offset) joined by two XGMII directions with a propagation delay of LINK columns (6400 ps each; tsn_delay). The Carcilator foreign monitor tsn_gptp_mon (crates/tsn-carc)
// assembles the frames of both directions and judges them (rules TSN-A*, docs/ref/tsn/rules.md); it compares the meanLinkDelay and neighborRateRatio that ROLE 0 reports with its own
// computation from the timestamps on the wire and with the true values, and ends the run after RUN_COLS columns.
//
//   +FAULT=n  20 .. 36: see tsn_gptp.sv    +SEED=n  does not change this bench (the stimulus is deterministic: a seed run repeats seed 1)
`timescale 1ps/1ps

module tb;
  parameter integer LINK = 100;            // columns of one-way propagation delay: 640 ns (a far link: 160 columns = 1024 ns)
  parameter integer PEER_PPM = 37;
  parameter integer BM = 0;                // 1: best timeTransmitter clock algorithm bench (tsn_gptp.sv)
  parameter integer P1_A = 246;
  parameter integer P1_B = 248;
  parameter longint WATCH_US = 20000;
  parameter longint RUN_COLS = 2000000;

  // runtime values of the sweep (+LINK=columns +PPM=ppm +OFF=ps; the monitor and tsn_gptp.sv read the same plusargs)
  integer link_c, ppm_v;
  longint off_v;
  initial begin
    link_c = LINK; ppm_v = PEER_PPM; off_v = 123456789;
    if ($value$plusargs("LINK=%d", link_c)) ;
    if ($value$plusargs("PPM=%d", ppm_v)) ;
    if ($value$plusargs("OFF=%d", off_v)) ;
  end

  logic clk = 1'b1;
  always #3200 clk = ~clk;
  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;
  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [63:0] a_tx_d, b_tx_d, a_rx_d, b_rx_d;
  wire [7:0] a_tx_c, b_tx_c, a_rx_c, b_rx_c;
  wire [63:0] mld, nrr;
  wire m_v, pm_v;
  wire bm_v, bm_to, te_v, pbm_v, pbm_to, pte_v;
  wire [2:0] bm_state, pbm_state;
  wire [7:0] bm_p1, bm_p2, pbm_p1, pbm_p2;
  wire [31:0] bm_q, pbm_q;
  wire [63:0] bm_cid, pbm_cid, te_est, te_rxt, pte_est, pte_rxt;
  wire [15:0] bm_steps, pbm_steps;
  wire [63:0] pmld, pnrr;
  tsn_gptp #(.ROLE(0), .PPM(0), .OFF(0), .BM(BM), .P1(P1_A)) sta (.clk(clk), .rst_n(rst_n), .fault(fault), .rx_d(a_rx_d), .rx_c(a_rx_c), .tx_d(a_tx_d), .tx_c(a_tx_c), .mld_ps(mld), .nrr_ppt(nrr), .m_v(m_v),
      .bm_v(bm_v), .bm_state(bm_state), .bm_p1(bm_p1), .bm_q(bm_q), .bm_p2(bm_p2), .bm_cid(bm_cid), .bm_steps(bm_steps), .bm_to(bm_to), .te_v(te_v), .te_est(te_est), .te_rxt(te_rxt));
  tsn_gptp #(.ROLE(1), .PPM(PEER_PPM), .OFF(123456789), .BM(BM), .P1(P1_B)) stb (.clk(clk), .rst_n(rst_n), .fault(fault), .rx_d(b_rx_d), .rx_c(b_rx_c), .tx_d(b_tx_d), .tx_c(b_tx_c), .mld_ps(pmld), .nrr_ppt(pnrr), .m_v(pm_v),
      .bm_v(pbm_v), .bm_state(pbm_state), .bm_p1(pbm_p1), .bm_q(pbm_q), .bm_p2(pbm_p2), .bm_cid(pbm_cid), .bm_steps(pbm_steps), .bm_to(pbm_to), .te_v(pte_v), .te_est(pte_est), .te_rxt(pte_rxt));
  tsn_delay d_ab (.clk(clk), .n(link_c), .d(a_tx_d), .c(a_tx_c), .qd(b_rx_d), .qc(b_rx_c));
  tsn_delay d_ba (.clk(clk), .n(link_c), .d(b_tx_d), .c(b_tx_c), .qd(a_rx_d), .qc(a_rx_c));

  // the grandmaster time at the instant the time receiver timestamped its Sync, from the clock of ROLE 1 (t + OFF + t x PPM / 10^6): the error of the time receiver's synchronized time
  wire signed [63:0] te_err = $signed(te_est) - ($signed(te_rxt) + off_v + ($signed(te_rxt) * ppm_v) / 1000000);

  wire [31:0] viol;
  wire done;
  tsn_gptp_mon #(.LINK_PS(LINK * 6400), .PEER_PPT(PEER_PPM * 1000000), .RUN_COLS(RUN_COLS), .BM(BM), .P1_A(P1_A), .P1_B(P1_B)) mon (.clk(clk), .a_d(a_tx_d), .a_c(a_tx_c), .b_d(b_tx_d), .b_c(b_tx_c), .mld(mld), .nrr(nrr), .m_v(m_v), .bm_v(bm_v), .bm_state(bm_state), .bm_p1(bm_p1), .bm_q(bm_q), .bm_p2(bm_p2), .bm_cid(bm_cid), .bm_steps(bm_steps), .bm_to(bm_to), .te_v(te_v), .te_err(te_err), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("TSN E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
