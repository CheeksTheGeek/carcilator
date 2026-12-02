// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// An eUSB2 V2.0 PHY in Compliance Mode (eUSB2 V2.0 3.7.5, 3.8.5, 3.9.3, 3.9.4): the Operational Mode register (5) with the TP Trigger bit d7, the
// Error Count register (6), and the transmitter of the test patterns of Table 3-19 (SYNC of 40 bits, the body, EOP of 8 bits, THSXIPDSD of 32 bit
// times between bursts). The RTL twin of the Rust `TpDev` (crates/usb/src/eusb2_v2_bench.rs). One tick = one HS1 bit time (TICK_PS = 2083).
//   a (bench -> RTL): [7:0] value [8] write strobe [17:16] 0 write Operational Mode, 1 write Error Count, 2 the receiver sees `value` bit errors
//   b (RTL -> bench): [1:0] phase (0 idle, 1 SYNC, 2 body, 3 EOP) [2] body bit [3] d7 [15:8] Error Count
// fault: 1 the pattern starts 31 bit times after the write (EUSB-50), 2 d7 cleared when the pattern starts (EUSB-50), 3 the Error Count is not
//        reset by the Operational Mode write (EUSB-51), 4 it wraps instead of saturating (EUSB-51), 5 TP(5) has a wrong bit (EUSB-52), 6 the gap
//        between bursts is 31 bit times (EUSB-53), 7 d7 is never cleared (EUSB-50).
`timescale 1ps/1ps

module eusb2_tp #(
  parameter int TICK_PS = 2083
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  logic [7:0] opmode, n_opmode, val;
  logic d7, n_d7, bitv, wr;
  logic [2:0] tp, n_tp;
  logic [1:0] mode, sel, phase;
  logic [15:0] l16, n_l16;
  logic [6:0] l7, n_l7;
  int count, n_count, stage, n_stage, cnt, n_cnt, burst, n_burst, body_i, n_body, ones, n_ones, plen, pbursts, gap, sum;
  logic out16;

  always_comb begin
    wr = a[8]; val = a[7:0]; sel = a[17:16];
    n_opmode = opmode; n_count = count; n_d7 = d7; n_tp = tp; n_stage = stage; n_cnt = cnt; n_burst = burst;
    n_l16 = l16; n_l7 = l7; n_body = body_i; n_ones = ones;
    mode = 2'd0;
    if (wr) begin
      case (sel)
        2'd0: begin
          n_opmode = val;
          mode = val[1:0];
          if ((mode == 2'd1 || mode == 2'd2) && fault != 4'd3) n_count = 0;
          if (val[7] && (mode == 2'd1 || mode == 2'd2)) begin
            n_d7 = 1'b1; n_tp = val[5:3]; n_stage = 1; n_cnt = (fault == 4'd1) ? 31 : 32; n_burst = 0;
          end
        end
        2'd1: n_count = val;
        default: begin
          sum = count + val;
          if (fault == 4'd4) n_count = sum & 255;
          else n_count = (sum > 255) ? 255 : sum;
        end
      endcase
    end
    case (n_tp)
      3'd0: begin plen = 3000000; pbursts = 1; end
      3'd1: begin plen = 3000000; pbursts = 1; end
      3'd2: begin plen = 8192; pbursts = 1000; end
      3'd3: begin plen = 1000; pbursts = 10000; end
      3'd4: begin plen = 8; pbursts = 100000; end
      3'd5: begin plen = 128000; pbursts = 1; end
      default: begin plen = 1; pbursts = 1; end
    endcase
    gap = (fault == 4'd6) ? 31 : 32;
    phase = 2'd0; bitv = 1'b0; out16 = 1'b0;
    if (n_stage == 1) begin
      n_cnt = n_cnt - 1;
      if (n_cnt == 0) begin
        n_stage = 2; n_cnt = 0; n_l16 = 16'hFFFF; n_l7 = 7'h7F; n_ones = 0; n_body = 0;
        if (fault == 4'd2) n_d7 = 1'b0;
      end
    end
    case (n_stage)
      2: begin
        phase = 2'd1;
        n_cnt = n_cnt + 1;
        if (n_cnt == 40) begin n_stage = 3; n_cnt = 0; end
      end
      3: begin
        phase = 2'd2;
        case (n_tp)
          3'd0: bitv = n_body[0];
          3'd5: bitv = ((n_body % 128) >= 64);
          3'd1, 3'd2: begin
            if (n_ones == 6) bitv = 1'b0;
            else begin
              out16 = n_l16[15];
              n_l16 = {n_l16[14:0], 1'b0};
              if (out16) n_l16 = n_l16 ^ 16'h0039;
              bitv = out16;
            end
            n_ones = bitv ? n_ones + 1 : 0;
          end
          default: begin
            bitv = n_l7[6];
            n_l7 = {n_l7[5:0], n_l7[6] ^ n_l7[5]};
          end
        endcase
        if (fault == 4'd5 && n_tp == 3'd5 && n_body == 5000) bitv = !bitv;
        n_body = n_body + 1;
        if (n_body == plen) begin n_stage = 4; n_cnt = 0; end
      end
      4: begin
        phase = 2'd3;
        n_cnt = n_cnt + 1;
        if (n_cnt == 8) begin
          n_burst = n_burst + 1;
          if (n_burst >= pbursts) begin
            n_stage = 0;
            if (fault != 4'd7) n_d7 = 1'b0;
          end else begin
            n_stage = 5; n_cnt = 0;
          end
        end
      end
      5: begin
        n_cnt = n_cnt + 1;
        if (n_cnt >= gap) begin
          n_stage = 2; n_cnt = 0; n_l16 = 16'hFFFF; n_l7 = 7'h7F; n_ones = 0; n_body = 0;
        end
      end
      default: ;
    endcase
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      opmode <= 8'd0; count <= 0; d7 <= 1'b0; tp <= 3'd0; stage <= 0; cnt <= 0; burst <= 0; l16 <= 16'hFFFF; l7 <= 7'h7F; body_i <= 0; ones <= 0;
      b <= 32'd0;
    end else begin
      opmode <= n_opmode; count <= n_count; d7 <= n_d7; tp <= n_tp; stage <= n_stage; cnt <= n_cnt; burst <= n_burst; l16 <= n_l16; l7 <= n_l7;
      body_i <= n_body; ones <= n_ones;
      b <= {16'd0, ((n_count > 255) ? 8'd255 : n_count[7:0]), 4'd0, n_d7, bitv, phase};
    end
  end
endmodule
