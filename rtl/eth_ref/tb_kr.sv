// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH 10GBASE-KR link training, receive side (IEEE 802.3-2022 72.6.10.4, Figures 72-4 and 72-5): the testbench is the line and the remote end, one evaluation per training frame (the frame
// clock period is +FRAME_PS, default 500 ns, defined here: 500 ms of max_wait_timer is one million frames): from frame MK_AT the markers on the line are valid, +INJ_AT / +INJ_N corrupt
// that many consecutive markers, the local receiver is trained from frame TR_AT (never with +NOTRAIN=1) and the remote end ready from RD_AT. The reference receiver (eth_kr_fsm.sv) shows
// frame_lock and the training state; the Carcilator monitor eth_kr_mon compares them with the models of crates/eth (`TrainJudge`: ETH-R8 frame lock, ETH-R9 training diagram).
//
//   +BADN=n +GOODN=n +WAITF=n +MAXWAIT_PS=n  (the receiver: eth_kr_fsm.sv)   +MK_AT=n +INJ_AT=n +INJ_N=n +TR_AT=n +RD_AT=n +NOTRAIN=1 +FRAME_PS=n
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_MS = 3000;

  logic clk = 1'b0;
  longint fps;
  initial begin
    fps = 500000;
    if ($value$plusargs("FRAME_PS=%d", fps)) ;
    forever #(fps / 2) clk = ~clk;
  end

  integer tick_n, mk_at, inj_at, inj_n, tr_at, rd_at, notrain, fv;
  initial begin
    tick_n = 0; mk_at = 3; inj_at = -1; inj_n = 0; tr_at = 12; rd_at = 20; notrain = 0;
    if ($value$plusargs("MK_AT=%d", fv)) mk_at = fv;
    if ($value$plusargs("INJ_AT=%d", fv)) inj_at = fv;
    if ($value$plusargs("INJ_N=%d", fv)) inj_n = fv;
    if ($value$plusargs("TR_AT=%d", fv)) tr_at = fv;
    if ($value$plusargs("RD_AT=%d", fv)) rd_at = fv;
    if ($value$plusargs("NOTRAIN=%d", fv)) notrain = fv;
  end
  always @(posedge clk) tick_n <= tick_n + 1;

  wire enable = (tick_n >= 1);
  wire marker_valid = (tick_n >= mk_at) && !((tick_n >= inj_at) && (tick_n < inj_at + inj_n));
  wire rx_trained = (notrain == 0) && (tick_n >= tr_at);
  wire remote_ready = (tick_n >= rd_at);
  wire [2:0] state;
  wire frame_lock;
  eth_kr_fsm dut (.clk(clk), .enable(enable), .marker_valid(marker_valid), .rx_trained(rx_trained), .remote_ready(remote_ready), .state(state), .frame_lock(frame_lock));

  wire [31:0] viol;
  wire done;
  eth_kr_mon mon (.clk(clk), .enable(enable), .marker_valid(marker_valid), .rx_trained(rx_trained), .remote_ready(remote_ready), .state(state), .frame_lock(frame_lock),
                  .ext_done(state == 3'd5 || state == 3'd6), .viol(viol), .done(done));

  initial begin
    #(WATCH_MS * 1000000000);
    $display("ETH E2E FAIL: watchdog (%0d ms) viol=%0d state=%0d", WATCH_MS, viol, state);
    $finish;
  end
endmodule
