// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// EHSET host (Embedded Hi-speed Host Electrical Test procedure 1.01, 3.3 / 3.4): the RTL twin of the Rust `EhsetHost`
// (crates/usb/src/tm.rs). One tick = one microframe (TICK_PS = 125 us). On the enumeration of the fixture (VID 0x1A0A, `vid_ok`) the
// host enters the test mode of the PID, or issues SOFs for 15 s and then takes the step (single step request / suspend), and for
// 0x0106 suspends the port, resumes after 15 s with a ResumeK of 20 ms and sends the first SOF.
//   a (bench -> RTL): [0] enum_v [16:1] pid [17] vid_ok
//   b (RTL -> bench): [0] sof_v [1] mode_v [4:2] mode (selector) [5] step_v [6] term_off [7] k_end [8] done
// fault: 1 PID 0x0102 enters Test_K (TM-9), 2 SOFs for 14 s only (TM-10), 3 leaves high-speed 26 microframes after the last SOF
//        (3.25 ms, TM-11), 4 the first SOF 25 microframes after the end of ResumeK (3.125 ms, TM-12).
`timescale 1ps/1ps

module ehset_host #(
  parameter int TICK_PS = 125000000
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  localparam int DELAY_TICKS = 120000;      // 15 s of 125 us microframes
  localparam int DELAY_SHORT = 112000;      // 14 s
  localparam int K_TICKS = 160;             // ResumeK of 20 ms

  localparam logic [3:0] IDLE = 4'd0, MODEW = 4'd1, SOFS = 4'd2, SUSPG = 4'd3, SUSPD = 4'd4, RESK = 4'd5, AFTK = 4'd6, DONE = 4'd7;

  wire        enum_v = a[0];
  wire [15:0] pid = a[16:1];
  wire        vid_ok = a[17];

  logic [3:0]  st;
  logic [31:0] cnt;
  logic [15:0] pid_q;

  logic [3:0]  n_st;
  logic [31:0] n_cnt;
  logic [15:0] n_pid;
  logic        o_sof, o_mode_v, o_step, o_term, o_kend, o_done;
  logic [2:0]  o_mode;

  always_comb begin
    n_st = st; n_cnt = cnt; n_pid = pid_q;
    o_sof = 1'b0; o_mode_v = 1'b0; o_step = 1'b0; o_term = 1'b0; o_kend = 1'b0; o_mode = 3'd0;
    if (enum_v && st == IDLE) begin
      n_pid = pid; n_cnt = 32'd0;
      if (vid_ok && pid >= 16'h0101 && pid <= 16'h0104) n_st = MODEW;
      else if (vid_ok && pid >= 16'h0106 && pid <= 16'h0108) n_st = SOFS;
      else n_st = DONE;
    end
    case (st)
      MODEW: begin
        n_cnt = cnt + 1;
        if (n_cnt >= 8) begin
          o_mode_v = 1'b1;
          case (pid_q)
            16'h0101: o_mode = 3'd3;
            16'h0102: o_mode = (fault == 4'd1) ? 3'd2 : 3'd1;
            16'h0103: o_mode = 3'd2;
            default:  o_mode = 3'd4;
          endcase
          n_st = DONE;
        end
      end
      SOFS: begin
        o_sof = 1'b1;
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd2) ? DELAY_SHORT : DELAY_TICKS)) begin
          o_step = 1'b1;
          if (pid_q == 16'h0106) begin
            o_sof = 1'b0; n_cnt = 32'd0; n_st = SUSPG;
          end else n_st = DONE;
        end
      end
      SUSPG: begin
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd3) ? 26 : 24)) begin o_term = 1'b1; n_cnt = 32'd0; n_st = SUSPD; end
      end
      SUSPD: begin
        n_cnt = cnt + 1;
        if (n_cnt >= DELAY_TICKS) begin n_cnt = 32'd0; n_st = RESK; end
      end
      RESK: begin
        n_cnt = cnt + 1;
        if (n_cnt >= K_TICKS) begin o_kend = 1'b1; n_cnt = 32'd0; n_st = AFTK; end
      end
      AFTK: begin
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd4) ? 25 : 2)) begin o_sof = 1'b1; n_st = DONE; end
      end
      default: ;
    endcase
    o_done = (n_st == DONE) && !o_sof;
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= IDLE; cnt <= 32'd0; pid_q <= 16'd0; b <= 32'd0;
    end else begin
      st <= n_st; cnt <= n_cnt; pid_q <= n_pid;
      b <= {23'd0, o_done, o_kend, o_term, o_step, o_mode, o_mode_v, o_sof};
    end
  end
endmodule
