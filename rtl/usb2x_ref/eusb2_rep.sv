// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// eUSB2 dual-role repeater control state machine (eUSB2 1.2 chapter 5): Default, the host repeater states of 5.3 and the peripheral repeater
// states of 5.4, one event per tick. The RTL twin of the Rust `RepDevice` (crates/usb/src/eusb2_rsm.rs); the transition function `rsm_next` is
// generated from the table of that file (eusb2_rep_tbl.svh), the outputs (REP / NREP, RPD, USB 2.0 transceiver, eSE1, the ACK of a Repeater
// Configuration, the TSTROBE of an HS to FS entry) are written here. One tick = TICK_PS (62500 ps, any value works).
//   a (bench -> RTL): [7:0] event code + 1 (0: no event); the codes are those of `usb::eusb2_rsm::Ev`
//   b (RTL -> bench): [4:0] state [5] REP mode [6] RPD enabled [7] USB 2.0 transceiver enabled [8] eSE1 driven [9] ACK [10] TSTROBE
// fault: 1 Default accepts CM.Reset (EUSB-30), 2 Connect.Announce + CM.Reset skips CM.Reset (EUSB-31), 3 Reset.SE0 + device chirp skips
//        Reset.Chirp (EUSB-32), 4 L0.Idle + CM.L1 goes to Lx.Resume (EUSB-33), 5 peripheral Lx.Wake + wake without Resume goes to L0.Idle
//        (EUSB-34), 6 Reset.Chirp (host chirp) ignores Port Reset (EUSB-35), 7 REP mode in host L0.Idle (EUSB-36), 8 USB 2.0 transceiver
//        enabled in Default (EUSB-37), 9 no ACK of a Repeater Configuration (EUSB-37), 10 eSE1 driven in Connect.Announce (EUSB-37),
//        11 no TSTROBE at the HS to FS entry (EUSB-37).
`timescale 1ps/1ps

module eusb2_rep #(
  parameter int TICK_PS = 62500
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  `include "eusb2_rep_tbl.svh"

  logic [4:0] st, n_st;
  logic [5:0] ev;
  logic has, o_rep, o_rpd, o_tx2, o_ese1, o_ack, o_strobe;

  always_comb begin
    has = (a[7:0] != 8'd0);
    ev = 6'(a[7:0] - 8'd1);
    n_st = st;
    if (has) begin
      n_st = rsm_next(st, ev);
      if (fault == 4'd1 && st == 5'd0 && ev == 6'd5) n_st = 5'd3;
      if (fault == 4'd2 && st == 5'd2 && ev == 6'd5) n_st = 5'd4;
      if (fault == 4'd3 && st == 5'd4 && ev == 6'd15) n_st = 5'd9;
      if (fault == 4'd4 && st == 5'd10 && ev == 6'd7) n_st = 5'd14;
      if (fault == 4'd5 && st == 5'd30 && ev == 6'd34) n_st = 5'd25;
      if (fault == 4'd6 && st == 5'd7 && ev == 6'd0) n_st = 5'd7;
    end
    o_rep = (n_st == 5'd11) || (n_st == 5'd12) || (n_st == 5'd26) || (n_st == 5'd27) || (fault == 4'd7 && n_st == 5'd10);
    o_rpd = 1'b1;
    o_tx2 = (n_st == 5'd1) || (n_st == 5'd17) || (n_st >= 5'd5 && n_st <= 5'd8) || (n_st >= 5'd10 && n_st <= 5'd12) || (n_st >= 5'd25 && n_st <= 5'd27)
            || (fault == 4'd8 && n_st == 5'd0);
    o_ese1 = (fault == 4'd10) && (n_st == 5'd2);
    o_ack = has && (st == 5'd0) && (ev == 6'd1 || ev == 6'd2) && (fault != 4'd9);
    o_strobe = has && (st == 5'd10 || st == 5'd25) && (ev == 6'd25) && (fault != 4'd11);
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= 5'd0;
      b <= {21'd0, 1'b0, 1'b0, 1'b0, 1'b0, 1'b1, 1'b0, 5'd0};
    end else begin
      st <= n_st;
      b <= {21'd0, o_strobe, o_ack, o_ese1, o_tx2, o_rpd, o_rep, n_st};
    end
  end
endmodule
