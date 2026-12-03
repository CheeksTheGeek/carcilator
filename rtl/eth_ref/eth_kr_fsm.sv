// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the receive side of the 10GBASE-KR link training (IEEE 802.3-2022 72.6.10.4): the training frame lock diagram (Figure 72-4: two consecutive good markers lock, five
// consecutive bad ones in lock slip, a bad marker while not locked slips at once) and the training diagram (Figure 72-5: INITIALIZE, SEND_TRAINING, TRAIN_LOCAL, TRAIN_REMOTE, LINK_READY,
// SEND_DATA and TRAINING_FAILURE with max_wait_timer, 500 ms, and wait_timer, 100 .. 300 frames), evaluated once per training frame (`clk` is the frame clock), written independently of
// crates/eth. One transition per frame.
//
// Plusargs: +BADN / +GOODN (the lock diagram: 5 / 2), +WAITF (frames of wait_timer, 150), +MAXWAIT_PS (500 ms).
`timescale 1ps/1ps

module eth_kr_fsm (
  input  logic       clk,
  input  logic       enable,
  input  logic       marker_valid,
  input  logic       rx_trained,
  input  logic       remote_ready,
  output logic [2:0] state,
  output logic       frame_lock
);
  integer good, bad, waitf, left, badn, goodn, pv;
  longint maxwait, lv, now_t;
  reg [2:0] ns;

  initial begin
    good = 0; bad = 0; left = 0; badn = 5; goodn = 2; waitf = 150; maxwait = 64'd500000000000;
    if ($value$plusargs("BADN=%d", pv)) badn = pv;
    if ($value$plusargs("GOODN=%d", pv)) goodn = pv;
    if ($value$plusargs("WAITF=%d", pv)) waitf = pv;
    if ($value$plusargs("MAXWAIT_PS=%d", lv)) maxwait = lv;
    state = 3'd0; frame_lock = 1'b0;
  end

  always @(posedge clk) begin
    now_t = $time;
    // the diagram of Figure 72-5 from the values visible now
    ns = state;
    case (state)
      3'd0: if (enable) ns = 3'd1;
      3'd1: if (now_t >= maxwait) ns = 3'd6; else if (frame_lock) ns = 3'd2;
      3'd2: if (now_t >= maxwait) ns = 3'd6; else if (!frame_lock) ns = 3'd1; else if (rx_trained) ns = 3'd3;
      3'd3: begin
        if (now_t >= maxwait) ns = 3'd6;
        else if (!frame_lock || !rx_trained) ns = 3'd1;
        else if (remote_ready) begin ns = 3'd4; left = waitf; end
      end
      3'd4: begin
        if (left > 0) left = left - 1;
        if (left == 0) ns = 3'd5;
      end
      default: ;
    endcase
    state <= ns;
    // Figure 72-4: one marker test per frame
    if (marker_valid) begin
      good = good + 1; bad = 0;
      if (good >= goodn) frame_lock <= 1'b1;
    end else begin
      bad = bad + 1; good = 0;
      if (bad >= badn || !frame_lock) begin frame_lock <= 1'b0; bad = 0; end
    end
  end
endmodule
