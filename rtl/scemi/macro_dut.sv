// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The macro-based example: a DUT on two controlled clocks and its transactor.
//
// DUT (clocks: fast = 1/1, slow = 4/1 with a 50/50 duty cycle):
//   mul_dut   on fast: counts the cclock cycles since Creset (cnt) and multiplies a * b in three cycles while `go` is high
//             (result valid with `done`);
//   slow_dut  on slow: counts its cclock cycles.
// Transactor (on uclock): takes a 64 bit message {b, a} from the SceMiMessageInPort, raises `go`, lets the controlled clocks run
// (ReadyForCclock high) until `done`, then stops controlled time again (ReadyForCclock low) and returns {cnt_slow, cnt_fast, result}
// (96 bits) on the SceMiMessageOutPort. ReadyForCclock is low whenever the transactor waits for software, so the DUT's cycle counts
// do not depend on how long the software takes. One extra edge runs after the capture to clear `done` (state FLUSH).
//
// XFAULT (+SCEMI_XFAULT=<n>): 1 drops ReceiveReady of the input port before a message moved (SCEMI-M-RDY-HOLD); 4 asserts
// ReceiveReady three cycles late, so a message waits with TransmitReady up (a clean run by itself; with the
// infrastructure faults droptr / changedata it shows SCEMI-M-RDY-HOLD / SCEMI-M-RDY-DATA); 5 holds ReadyForCclock low while
// Creset is high (a clean run by itself: the edges are forced; with the engine fault readyinreset, SCEMI-M-CLK-FORCED). +SCEMI_SLOWSTALL=<cycles>: the slow clock's control lowers its
// ReadyForCclock for that many uclock cycles at the start of every message, while the DUT runs (controlled time stops just in time for the slow edge).

`timescale 1ps/1ps

module mul_dut (
  input  logic cclk, input logic creset, input logic go, input logic [31:0] a, b,
  output logic done, output logic [31:0] result, output logic [31:0] cnt
);
  logic [1:0] stage;
  always @(posedge cclk) begin
    if (creset) begin
      cnt <= 32'd0;
      stage <= 2'd0;
      done <= 1'b0;
      result <= 32'd0;
    end else begin
      cnt <= cnt + 32'd1;
      if (go) begin
        if (stage == 2'd2) begin
          result <= a * b;
          done <= 1'b1;
        end else stage <= stage + 2'd1;
      end else begin
        stage <= 2'd0;
        done <= 1'b0;
      end
    end
  end
endmodule

module slow_dut (input logic cclk, input logic creset, output logic [31:0] cnt);
  always @(posedge cclk) begin
    if (creset) cnt <= 32'd0;
    else cnt <= cnt + 32'd1;
  end
endmodule

module macro_xactor #(parameter int SLOWNUM = 2) (
  input  logic fast_clk, slow_clk, creset,
  output logic go,
  output logic [31:0] a, b,
  input  logic done,
  input  logic [31:0] result, cnt_fast, cnt_slow
);
  logic uclk, ureset;
  logic rdy_f, cen_f, rdy_s, cen_s;
  SceMiClockControl #(.ClockNum(1)) ccf (.Uclock(uclk), .Ureset(ureset), .ReadyForCclock(rdy_f), .CclockEnabled(cen_f),
                                          .ReadyForCclockNegEdge(1'b1), .CclockNegEdgeEnabled());
  SceMiClockControl #(.ClockNum(SLOWNUM)) ccs (.Uclock(), .Ureset(), .ReadyForCclock(rdy_s), .CclockEnabled(cen_s),
                                          .ReadyForCclockNegEdge(1'b1), .CclockNegEdgeEnabled());

  logic tr_in, rr_in, tr_out, rr_out;
  logic [63:0] msg_in;
  logic [95:0] msg_out;
  SceMiMessageInPort  #(.PortWidth(64)) cmd (.TransmitReady(tr_in), .ReceiveReady(rr_in), .Message(msg_in));
  SceMiMessageOutPort #(.PortWidth(96)) rsp (.TransmitReady(tr_out), .ReceiveReady(rr_out), .Message(msg_out));

  typedef enum logic [1:0] {IDLE, RUN, FLUSH, SEND} state_t;
  state_t st;
  // ReadyForCclock is a function of the state, so it gates the very next edge: controlled time runs while the DUT works (RUN), for
  // exactly one more edge after `done` was captured (FLUSH clears `done`), and stops whenever the transactor waits for software
  assign rdy_f = ureset ? (xfault != 5) : ((st == RUN) || (st == FLUSH && !cen_f));
  int xfault = 0;
  int slowstall = 0;
  int stall_left = 0;
  int toggle = 0;
  initial begin
    void'($value$plusargs("SCEMI_XFAULT=%d", xfault));
    void'($value$plusargs("SCEMI_SLOWSTALL=%d", slowstall));
  end

  always @(posedge uclk) begin
    if (ureset) begin
      st <= IDLE;
      rr_in <= 1'b0;
      tr_out <= 1'b0;
      go <= 1'b0;
      rdy_s <= 1'b1;
      toggle <= 0;
    end else begin
      case (st)
        IDLE: begin
          rr_in <= 1'b1;
          // xfault 1: ReceiveReady comes and goes without a message; xfault 4: ReceiveReady only every fourth cycle (a message waits)
          if (xfault == 1 && toggle < 3) begin
            toggle <= toggle + 1;
            rr_in <= toggle[0];
          end
          if (xfault == 4 && toggle < 3) begin
            toggle <= toggle + 1;
            rr_in <= 1'b0;
          end
          if (tr_in && rr_in) begin
            a <= msg_in[31:0];
            b <= msg_in[63:32];
            go <= 1'b1;
            rr_in <= 1'b0;
            toggle <= 0;
            st <= RUN;
          end
        end
        RUN: begin
          if (cen_f && done) begin
            msg_out <= {cnt_slow, cnt_fast, result};
            go <= 1'b0;
            st <= FLUSH;
          end
        end
        FLUSH: begin
          if (cen_f) begin
            tr_out <= 1'b1;
            st <= SEND;
          end
        end
        SEND: begin
          if (tr_out && rr_out) begin
            tr_out <= 1'b0;
            st <= IDLE;
          end
        end
      endcase
      // the slow clock's transactor lowers its ready once while the DUT runs
      if (slowstall > 0 && st == RUN && cen_f && stall_left == 0) begin
        stall_left <= slowstall;
        rdy_s <= 1'b0;
      end else if (stall_left > 0) begin
        stall_left <= stall_left - 1;
        if (stall_left == 1) rdy_s <= 1'b1;
      end
    end
  end
endmodule
