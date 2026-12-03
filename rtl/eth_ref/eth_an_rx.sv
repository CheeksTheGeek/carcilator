// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog references of three functions of backplane auto-negotiation (IEEE 802.3-2022 Clause 73), written from the clause independently of crates/eth:
//   eth_an_res  the resolution of the technology and the FEC mode from the two base pages (73.7.6 Table 73-5, 73.6.5): the highest priority technology ability bit common to both ends
//               (the reserved bits above A15 ignored) and the FEC mode (25GBASE-KR / CR: RS-FEC when either end requests F2, else BASE-R when either requests F3; 25GBASE-KR-S / CR-S: BASE-R
//               when either requests F2 or F3; 10 Gb/s per lane technologies: BASE-R only when both advertise F0 and one requests F1);
//   eth_an_arb  the arbitration state diagram (73.10.4 Figure 73-11, timers of Table 73-7: break_link_timer 60 .. 75 ms, link_fail_inhibit_timer 500 .. 510 ms), one evaluation per clock;
//   eth_an_np   the transmission of next pages (73.7.7.1, Figures 73-7 and 73-8, 28.2.3.4): the toggle bit of the first next page is the inverse of D11 of the base page and changes with every
//               new page, every page is sent three times, an end without more pages sends Null message pages while the partner continues.
//
//   +FAULT=n  220 ETH-A12 priorities of A13 and A4 swapped   221 ETH-A13 25GBASE-KR: RS-FEC only when both ends request it   222 ETH-A14 ACKNOWLEDGE DETECT goes on without the consistency match
//             223 ETH-A14 COMPLETE ACKNOWLEDGE does not go to NEXT PAGE WAIT   224 ETH-A15 the toggle bit of the first page equals D11   225 ETH-A15 the toggle bit does not change with a new page
//             226 ETH-A15 a page other than Null after the last page while the partner continues
//   +BREAK_PS +INH_PS  the timers of eth_an_arb (default 62 ms, 505 ms)
`timescale 1ps/1ps

module eth_an_res (
  input  logic        clk,
  input  logic [7:0]  fault,
  input  logic [23:0] loc,
  input  logic [23:0] lp,
  input  logic [3:0]  fec_l,
  input  logic [3:0]  fec_p,
  output logic        valid,
  output logic [4:0]  hcd,
  output logic [1:0]  fec
);
  integer pri [0:15];
  integer i, h;
  reg found;
  reg [15:0] common;
  reg [3:0] either;
  initial begin
    // Table 73-5, highest priority first (the technology ability bit)
    pri[0] = 15; pri[1] = 14; pri[2] = 8; pri[3] = 7; pri[4] = 6; pri[5] = 5; pri[6] = 13; pri[7] = 4;
    pri[8] = 3; pri[9] = 10; pri[10] = 9; pri[11] = 2; pri[12] = 1; pri[13] = 12; pri[14] = 11; pri[15] = 0;
    valid = 1'b0; hcd = 5'd0; fec = 2'd0;
  end
  always @(posedge clk) begin
    common = loc[15:0] & lp[15:0];
    found = 1'b0; h = 0;
    for (i = 0; i < 16; i = i + 1) begin
      if (!found) begin
        if (fault == 8'd220 && pri[i] == 13 && common[4] && common[13]) begin found = 1'b1; h = 4; end
        else if (common[pri[i]]) begin found = 1'b1; h = pri[i]; end
      end
    end
    valid <= found;
    hcd <= h[4:0];
    either = fec_l | fec_p;
    fec <= 2'd0;
    if (found) begin
      if (h == 10) begin
        if (fault == 8'd221 ? (fec_l[2] & fec_p[2]) : either[2]) fec <= 2'd2;
        else if (either[3]) fec <= 2'd1;
      end else if (h == 9) begin
        if (either[2] | either[3]) fec <= 2'd1;
      end else if (h >= 2 && h <= 5) begin
        if (fec_l[0] && fec_p[0] && either[1]) fec <= 2'd1;
      end
    end
  end
endmodule

module eth_an_arb (
  input  logic       clk,
  input  logic [7:0] fault,
  input  logic       ability_match,
  input  logic       acknowledge_match,
  input  logic       consistency_match,
  input  logic       nonce_match,
  input  logic       ack_finished,
  input  logic       np_rx,
  input  logic       np_tx,
  input  logic       an_receive_idle,
  input  logic       hcd_link_ok,
  input  logic       restart,
  output logic [3:0] state
);
  // 0 ENABLE, 1 ABILITY DETECT, 2 ACKNOWLEDGE DETECT, 3 COMPLETE ACKNOWLEDGE, 4 NEXT PAGE WAIT, 5 AN GOOD CHECK, 6 AN GOOD, 7 TRANSMIT DISABLE
  longint break_ps, inh_ps, entered, now_t, lv;
  reg [3:0] ns;
  reg entry;
  initial begin
    break_ps = 64'd62000000000; inh_ps = 64'd505000000000; entered = 0; entry = 1'b1; state = 4'd0;
    if ($value$plusargs("BREAK_PS=%d", lv)) break_ps = lv;
    if ($value$plusargs("INH_PS=%d", lv)) inh_ps = lv;
  end
  always @(posedge clk) begin
    now_t = $time;
    ns = state;
    if (restart && state != 4'd0) begin ns = 4'd7; entered = now_t; end   // a global transition: the state is entered again and its timer restarts
    else case (state)
      4'd0: ns = 4'd1;
      4'd1: begin
        if (ability_match && nonce_match) ns = 4'd7;
        else if (ability_match && !nonce_match) ns = 4'd2;
      end
      4'd2: begin
        if (acknowledge_match && (consistency_match || fault == 8'd222)) ns = 4'd3;
        else if ((acknowledge_match && !consistency_match) || an_receive_idle) ns = 4'd7;
      end
      4'd3: begin
        if (ack_finished && !np_tx && !np_rx) ns = 4'd5;
        else if (ack_finished && fault != 8'd223) ns = 4'd4;
      end
      4'd4: begin
        if (ack_finished && !np_tx && !np_rx) ns = 4'd5;
        else if (ability_match) ns = 4'd3;
      end
      4'd5: begin
        if (hcd_link_ok) ns = 4'd6;
        else if (now_t - entered >= inh_ps) ns = 4'd7;
      end
      4'd6: if (!hcd_link_ok) ns = 4'd7;
      4'd7: if (now_t - entered >= break_ps) ns = 4'd0;
      default: ;
    endcase
    if (ns != state) begin entered = now_t; end
    state <= ns;
  end
endmodule

module eth_an_np (
  input  logic        clk,
  input  logic [7:0]  fault,
  input  logic        base_d11,
  input  logic        partner_np,
  output logic [47:0] page,
  output logic        valid
);
  integer k, rep, npages;
  reg tog;
  reg [10:0] code;
  reg mp, np;
  reg [31:0] unf;
  initial begin
    k = 0; rep = 0; npages = 3; tog = 1'b0; valid = 1'b0; page = 48'd0; unf = 32'h0;
    if ($value$plusargs("NPAGES=%d", npages)) ;
  end
  always @(posedge clk) begin
    if (k == 0 && rep == 0) tog = (fault == 8'd224) ? base_d11 : ~base_d11;
    // the page k of the message, then Null message pages
    if (k < npages) begin
      code = 11'd2 + k[10:0]; mp = 1'b1; np = (k < npages - 1); unf = 32'h1111 * (k + 1);
    end else begin
      code = (fault == 8'd226) ? 11'd5 : 11'd1; mp = 1'b1; np = 1'b0; unf = 32'h0;
    end
    valid <= (k < npages) || partner_np;
    page <= {unf, np, 1'b0, mp, 1'b0, tog, code};
    rep = rep + 1;
    if (rep == 3) begin
      rep = 0;
      if (k < npages) begin
        k = k + 1;
        if (fault != 8'd225) tog = ~tog;
      end
    end
  end
endmodule
