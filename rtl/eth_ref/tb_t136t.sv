// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH PAM4 link training testbench at the frame level (IEEE 802.3-2022 136.8.11; V162 = 1: Clause 162 / 163): two PMD control functions (eth_pmd136.sv) evaluated once per training frame,
// the frame clock period FRAME_PS being a plusarg (default 2 us), so that max_wait_timer (3 s / 12 s), holdoff_timer (80 ms), wait_timer (25 .. 125 us), lost_training_lock (20 ms), the
// 275 ms lock expectation and the 2 ms handshake are measured in simulated time. The Carcilator monitor eth_t136_tick judges the PMD control diagram and its timers (K15..K19, K22, K23),
// the lock diagram (K14), the remote flags (K20), the lock deadline (K21) and the handshake judges (K9..K13).
//
// The line: the marker of a frame is valid at the receiver while the partner transmits training frames; +INJ_AT=n +INJ_N=m corrupt the markers of both receivers from frame n for m frames.
//   +FRAME_PS=n  +INJ_AT / +INJ_N  +RESTART_AT=n (a reset of both PMDs in frame n)  +NOEN=1 (mr_training_enable false)  +WIN=n (the response window of the monitor)
//   and the plusargs of eth_pmd136.sv (+RDELAY +MAXWAIT_PS +HOLD_PS +WAIT_PS +LOST_PS +BADN +GOODN +RRUN +USEQ +ADAPT +NOTRAIN)
//   +FAULT=n  180 ETH-K3 (not judged here)   183 ETH-K9   184 ETH-K10   185 ETH-K11   186 ETH-K12   187 ETH-K15   189 ETH-K22   190 ETH-K23
`timescale 1ps/1ps

module tb;
  parameter int V162 = 0;
  parameter longint WATCH_MS = 40000;

  logic clk = 1'b0;
  longint fps;
  longint half;
  initial begin
    fps = 2000000;
    if ($value$plusargs("FRAME_PS=%d", fps)) ;
    half = fps / 2;
    forever #(half) clk = ~clk;
  end
  logic rst_n = 1'b0;
  initial begin
    #(fps + fps / 2 + fps / 4) rst_n = 1'b1;
  end

  logic [7:0] fault;
  integer fv, inj_at, inj_n, restart_at, noen, tick_n;
  logic enable;
  initial begin
    fault = 8'd0; inj_at = -1; inj_n = 0; restart_at = -1; noen = 0; tick_n = 0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("INJ_AT=%d", fv)) inj_at = fv;
    if ($value$plusargs("INJ_N=%d", fv)) inj_n = fv;
    if ($value$plusargs("RESTART_AT=%d", fv)) restart_at = fv;
    if ($value$plusargs("NOEN=%d", fv)) noen = fv;
    enable = (noen == 0);
  end
  always @(posedge clk) tick_n <= tick_n + 1;

  wire [15:0] a_ctl, a_sts, b_ctl, b_sts;
  wire [3:0] a_state, b_state;
  wire a_lock, a_rlock, a_rready, a_trained, a_uq, a_txpre, a_rxpre, a_mku;
  wire b_lock, b_rlock, b_rready, b_trained, b_uq, b_txpre, b_rxpre, b_mku;
  wire [1:0] a_rmode, a_patm, a_tpm, a_txm, b_rmode, b_patm, b_tpm, b_txm;
  wire [31:0] a_ticks, b_ticks;
  wire en_a = (a_state >= 4'd1 && a_state <= 4'd4) || a_state == 4'd6;
  wire en_b = (b_state >= 4'd1 && b_state <= 4'd4) || b_state == 4'd6;
  wire inj = (tick_n >= inj_at) && (tick_n < inj_at + inj_n);
  wire mk_a = en_b && !inj;
  wire mk_b = en_a && !inj;
  wire restart = (tick_n == restart_at);

  eth_pmd136 #(.WHO(0), .V162(V162)) na (.clk(clk), .rst_n(rst_n), .fault(fault), .enable(enable), .restart(restart), .rx_ctl(b_ctl), .rx_sts(b_sts), .rx_marker_ok(mk_a), .rx_valid(1'b1),
    .tx_ctl(a_ctl), .tx_sts(a_sts), .state(a_state), .lock(a_lock), .rlock(a_rlock), .rready(a_rready), .trained(a_trained), .rmode(a_rmode), .pat_mode(a_patm), .tp_mode(a_tpm), .uq(a_uq),
    .tx_mode(a_txm), .tx_pre(a_txpre), .rx_pre(a_rxpre), .mk_used(a_mku), .ticks(a_ticks));
  eth_pmd136 #(.WHO(1), .V162(V162)) nb (.clk(clk), .rst_n(rst_n), .fault(fault), .enable(enable), .restart(restart), .rx_ctl(a_ctl), .rx_sts(a_sts), .rx_marker_ok(mk_b), .rx_valid(1'b1),
    .tx_ctl(b_ctl), .tx_sts(b_sts), .state(b_state), .lock(b_lock), .rlock(b_rlock), .rready(b_rready), .trained(b_trained), .rmode(b_rmode), .pat_mode(b_patm), .tp_mode(b_tpm), .uq(b_uq),
    .tx_mode(b_txm), .tx_pre(b_txpre), .rx_pre(b_rxpre), .mk_used(b_mku), .ticks(b_ticks));

  wire [31:0] a_pm = {11'd0, enable, rst_n, mk_a, a_mku, a_rxpre, a_txpre, a_txm, a_uq, a_tpm, a_rmode, a_trained, a_rready, a_rlock, a_lock, a_state};
  wire [31:0] b_pm = {11'd0, enable, rst_n, mk_b, b_mku, b_rxpre, b_txpre, b_txm, b_uq, b_tpm, b_rmode, b_trained, b_rready, b_rlock, b_lock, b_state};
  wire fin_a = (a_state == 4'd5) || (a_state == 4'd8);
  wire fin_b = (b_state == 4'd5) || (b_state == 4'd8);

  wire [31:0] viol;
  wire done;
  eth_t136_tick #(.V162(V162)) mon (.clk(clk), .a_ctl(a_ctl), .a_sts(a_sts), .a_pm(a_pm), .b_ctl(b_ctl), .b_sts(b_sts), .b_pm(b_pm), .restart(restart), .ext_done(fin_a & fin_b), .viol(viol), .done(done));

  initial begin
    #(WATCH_MS * 1000000000);
    $display("ETH E2E FAIL: watchdog (%0d ms) viol=%0d states=%0d/%0d", WATCH_MS, viol, a_state, b_state);
    $finish;
  end
endmodule
