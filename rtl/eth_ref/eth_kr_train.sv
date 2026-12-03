// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the 10GBASE-R KR training frame transmitter and the coefficient update process (IEEE 802.3-2022 72.6.10), written from the clause independently of
// crates/eth: one bit per UI clock; a frame is 4384 UI: the frame marker 0xFFFF0000 (ones first), the coefficient update field and the status report field of 16 cells each (cell 15
// first) as differential Manchester code of 8 UI per cell (a transition at each cell boundary, a mid-cell transition for a one), and the training pattern (PRBS11, 1 + x^9 + x^11: the
// bit n is the bit n - 9 XOR the bit n - 11 from an 11-bit seed, 4094 bits, then two zeros). Each node answers the requests of the partner (taps k = -1, 0, +1 in cell pairs 1:0, 3:2,
// 5:4) with the status of Figure 72-6 (1 updated, 2 minimum, 3 maximum, back to 0 once the request is hold) and requests increments on the three taps one after the other: a request
// is sent until the partner's status is not 0, then held until the status is 0 again. `p_cu` / `p_st` are the partner's fields as it sends them (latched one clock before a frame).
//
//   +FAULT=n  160 ETH-R1 marker bit 5 of frame 3 of node A is 0      161 ETH-R2 cell 5 of the update field of A's frame 3 has no transition at its boundary
//             162 ETH-R3 reserved cell 7 of A's update field is set (frame 3)   163 ETH-R4 reserved cell 8 of B's status field is set (frame 3)   164 ETH-R5 pattern bit 100 of A's frame 3 is flipped
//             165 ETH-R6 node B never reports a status   166 ETH-R7 node A changes its first request from increment to decrement before it was answered
`timescale 1ps/1ps

module eth_kr_train #(
  parameter int WHO = 0,
  parameter int FRAMES = 30
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic [15:0] p_cu,
  input  logic [15:0] p_st,
  output logic        bit_o,
  output logic        done,
  output logic [15:0] cu_o,
  output logic [15:0] st_o
);
  localparam integer FUI = 4384;
  reg [15:0] cu, st;
  reg [15:0] lp_cu, lp_st;
  reg pat [0:4095];
  reg lvl;
  integer pos, frame, k, i, tap, cl, hf, rq_tap, rq_state, rq_wait;
  reg [1:0] stt [0:2];
  reg [1:0] req;
  reg [10:0] seed;
  reg b;
  reg flipped;

  initial begin
    pos = 0; frame = 0; lvl = 1'b0; bit_o = 1'b0; done = 1'b0; rq_tap = 0; rq_state = 0; rq_wait = 0;
    for (k = 0; k < 3; k = k + 1) stt[k] = 2'd0;
    cu = 16'h0; st = 16'h0; cu_o = 16'h0; st_o = 16'h0;
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      pos = 0; frame = 0;
    end else begin
      if (pos == FUI - 1) begin lp_cu = p_cu; lp_st = p_st; end
      if (pos == 0) begin
        // the answers to the partner's request of the last frame (Figure 72-6, taps with 3 cells of range: the coefficient limits are not reached in the script)
        for (tap = 0; tap < 3; tap = tap + 1) begin
          req = lp_cu[2 * tap +: 2];
          if (frame > 0) begin
            if (stt[tap] == 2'd0) begin
              if (req == 2'd1 || req == 2'd2) stt[tap] = (WHO == 1 && fault == 8'd165) ? 2'd0 : 2'd1;
            end else if (req == 2'd0) stt[tap] = 2'd0;
          end
        end
        st = 16'h0;
        for (tap = 0; tap < 3; tap = tap + 1) st[2 * tap +: 2] = stt[tap];
        if (WHO == 1 && fault == 8'd163 && frame == 3) st[8] = 1'b1;
        // this node's requests: tap rq_tap is requested (increment) until the partner's status for it is not 0, then held until it is 0
        cu = 16'h0;
        if (frame >= 2 && rq_tap < 3) begin
          if (rq_state == 0) begin
            cu[2 * rq_tap +: 2] = 2'd1;
            if (WHO == 0 && fault == 8'd166 && rq_tap == 0 && rq_wait == 1) cu[2 * rq_tap +: 2] = 2'd2;
            rq_wait = rq_wait + 1;
            if (lp_st[2 * rq_tap +: 2] != 2'd0) begin rq_state = 1; cu[2 * rq_tap +: 2] = 2'd0; end
          end else begin
            if (lp_st[2 * rq_tap +: 2] == 2'd0) begin rq_state = 0; rq_tap = rq_tap + 1; rq_wait = 0; end
          end
        end
        if (WHO == 0 && fault == 8'd162 && frame == 3) cu[7] = 1'b1;
        cu_o <= cu; st_o <= st;
        // the training pattern of this frame
        seed = 11'h5A5 + 11'd37 * frame + (WHO == 0 ? 11'd0 : 11'd301);
        for (i = 0; i < 11; i = i + 1) pat[i] = seed[i];
        for (i = 11; i < 4094; i = i + 1) pat[i] = pat[i - 9] ^ pat[i - 11];
        pat[4094] = 1'b0; pat[4095] = 1'b0;
        if (WHO == 0 && fault == 8'd164 && frame == 3) pat[100] = ~pat[100];
      end
      // the bit of this position
      if (pos < 32) begin
        b = (pos < 16);
        if (WHO == 0 && fault == 8'd160 && frame == 3 && pos == 5) b = 1'b0;
        lvl = b;
      end else if (pos < 32 + 256) begin
        cl = (pos - 32) / 8;                 // 0..31: 0..15 update field (cl 15 first), 16..31 status
        hf = ((pos - 32) % 8) / 4;
        if (hf == 0 && ((pos - 32) % 4) == 0) begin
          // cl boundary: a transition
          if (!(WHO == 0 && fault == 8'd161 && frame == 3 && cl == 5)) lvl = ~lvl;
        end
        if (hf == 1 && ((pos - 32) % 4) == 0) begin
          // mid-cl: a transition for a one
          if (cl < 16 ? cu[15 - cl] : st[31 - cl]) lvl = ~lvl;
        end
        b = lvl;
      end else begin
        b = pat[pos - 288];
      end
      bit_o <= b;
      pos = pos + 1;
      if (pos == FUI) begin pos = 0; frame = frame + 1; if (frame >= FRAMES) done <= 1'b1; end
    end
  end
endmodule
