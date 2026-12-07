// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the PAM4 training frame transmitter and receiver front end (IEEE 802.3-2022 136.8.11.1, Figure 136-3; V162 = 1: Clause 162 / 163 fields), written from the clause
// independently of crates/eth: one PAM4 symbol (2 bits, 0 .. 3) per UI clock. A frame is 16 672 symbols: the marker (16 symbols 3, 16 symbols 0), the control and status field of 16 DME cells of
// 8 UI each (a 0 / 3 transition at the start of every cell, a mid-cell transition for a one, cell 15 first), the training pattern of 16 382 symbols of the PRBS13 generator of polynomial LANE
// (Table 136-8, default seed; PAM2: A -> 0 / 3, PAM4: Gray coded {A, B} 00 -> 0, 01 -> 1, 11 -> 2, 10 -> 3, precoded: P(j) = (G(j) - P(j-1)) mod 4 from P(-1) = 0), and two zero symbols.
// The fields, the mode of the pattern and the requests come from the PMD control function eth_pmd136.sv, evaluated once per frame. The receiver front end finds the marker of the partner's
// frame at its known position, decodes the DME cells (a coding violation makes the fields invalid, 136.8.11.1.2) and hands marker_ok, the fields and their validity to the PMD.
//
//   +FAULT=n  (frame 3 of node A) 191 ETH-K1 marker symbol 5 is 0   192 ETH-K2 no transition at the start of control cell 5   193 ETH-K6 pattern symbol 100 is wrong
//             194 ETH-K7 the second zero pad symbol is 3   195 ETH-K8 the pattern of frames 3 and 4 is precoded PAM4 while the status says PAM2
//             and the faults 180 .. 190 of eth_pmd136.sv
`timescale 1ps/1ps

module eth_pam4_tx #(
  parameter int WHO = 0,
  parameter int V162 = 0,
  parameter int LANE = 0,
  parameter int FRAMES = 60
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic [1:0]  rx_sym,
  output logic [1:0]  tx_sym,
  output logic        done,
  output logic [31:0] frames
);
  localparam integer FUI = 16672;

  reg tick;
  reg [15:0] rx_ctl_r, rx_sts_r, rx_ctl_w, rx_sts_w;
  reg rx_ok, rx_val, mk_bad, dme_bad;
  wire [15:0] c_ctl, c_sts;
  wire [3:0] c_state;
  wire c_lock, c_rlock, c_rready, c_trained, c_uq, c_txpre, c_rxpre, c_mku;
  wire [1:0] c_rmode, c_patm, c_tpm, c_txm;
  wire [31:0] c_ticks;
  eth_pmd136 #(.WHO(WHO), .V162(V162)) core (.clk(tick), .rst_n(rst_n), .fault(fault), .enable(1'b1), .restart(1'b0), .rx_ctl(rx_ctl_r), .rx_sts(rx_sts_r), .rx_marker_ok(rx_ok), .rx_valid(rx_val),
    .tx_ctl(c_ctl), .tx_sts(c_sts), .state(c_state), .lock(c_lock), .rlock(c_rlock), .rready(c_rready), .trained(c_trained), .rmode(c_rmode), .pat_mode(c_patm), .tp_mode(c_tpm), .uq(c_uq),
    .tx_mode(c_txm), .tx_pre(c_txpre), .rx_pre(c_rxpre), .mk_used(c_mku), .ticks(c_ticks));

  integer pos, rp, o, cl;
  reg [15:0] cu, su;
  reg [1:0] fmode;
  reg [12:0] pr;
  reg [12:0] tapm;
  reg [1:0] lvl, sym, g, pv, rx_prev, rx_a;
  reg a_bit, b_bit, fb, bitv;
  integer j;

  function [12:0] seedv(input integer p);
    begin
      case (p)
        0: seedv = 13'h1AA0;
        1: seedv = 13'h105C;
        2: seedv = 13'h0689;
        default: seedv = 13'h0822;
      endcase
    end
  endfunction

  function [12:0] tapv(input integer p);   // bit e - 1 for each exponent e of G(x) above 0
    begin
      case (p)
        0: tapv = (13'd1 << 0) | (13'd1 << 1) | (13'd1 << 11) | (13'd1 << 12);
        1: tapv = (13'd1 << 1) | (13'd1 << 2) | (13'd1 << 6) | (13'd1 << 12);
        2: tapv = (13'd1 << 1) | (13'd1 << 3) | (13'd1 << 7) | (13'd1 << 12);
        default: tapv = (13'd1 << 1) | (13'd1 << 4) | (13'd1 << 8) | (13'd1 << 12);
      endcase
    end
  endfunction

  initial begin
    pos = 0; tick = 1'b0; done = 1'b0; frames = 0; tx_sym = 2'd0; rx_ok = 1'b0; rx_val = 1'b0; rx_ctl_r = 16'h0; rx_sts_r = 16'h0; rx_ctl_w = 16'h0; rx_sts_w = 16'h0;
    mk_bad = 1'b0; dme_bad = 1'b0; lvl = 2'd0; pv = 2'd0; rx_prev = 2'd0; rx_a = 2'd0; cu = 16'h0; su = 16'h0; fmode = 2'd0; pr = 13'h0; tapm = tapv(LANE);
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      pos = 0; tick <= 1'b0; frames <= 32'd0; done <= 1'b0;
    end else begin
      // ---- the receive side: the partner symbol sampled now is the one it computed for position pos - 1
      rp = (pos == 0) ? FUI - 1 : pos - 1;
      if (rp < 32) begin
        if (rp == 0) begin mk_bad = 1'b0; dme_bad = 1'b0; end
        if (rx_sym != ((rp < 16) ? 2'd3 : 2'd0)) mk_bad = 1'b1;
      end else if (rp < 288) begin
        o = rp - 32;
        if (rx_sym != 2'd0 && rx_sym != 2'd3) dme_bad = 1'b1;
        if (o % 8 == 0) begin
          if (rx_sym == rx_prev) dme_bad = 1'b1;
          rx_a = rx_sym;
        end
        if (o % 8 == 4) begin
          bitv = (rx_sym != rx_a);
          if (o < 128) rx_ctl_w[15 - o / 8] = bitv; else rx_sts_w[15 - (o - 128) / 8] = bitv;
        end
      end
      if (rp == 288) begin
        rx_ok = !mk_bad; rx_val = !dme_bad; rx_ctl_r = rx_ctl_w; rx_sts_r = rx_sts_w;
      end
      rx_prev = rx_sym;
      // ---- the transmit side: the symbol for position pos
      tick <= (pos == FUI - 1);
      if (pos == 0) begin
        cu = c_ctl; su = c_sts;
        fmode = c_patm;
        if (fault == 8'd195 && WHO == 0 && (frames == 3 || frames == 4)) fmode = 2'd3;
        pr = seedv(LANE); pv = 2'd0;
      end
      if (pos < 16) begin
        sym = 2'd3;
        if (fault == 8'd191 && WHO == 0 && frames == 3 && pos == 5) sym = 2'd0;
      end else if (pos < 32) begin
        sym = 2'd0; lvl = 2'd0;
      end else if (pos < 288) begin
        o = pos - 32;
        cl = o / 8;
        if (o % 8 == 0) begin
          if (!(fault == 8'd192 && WHO == 0 && frames == 3 && cl == 5)) lvl = 2'd3 - lvl;
        end
        if (o % 8 == 4) begin
          if (cl < 16 ? cu[15 - cl] : su[31 - cl]) lvl = 2'd3 - lvl;
        end
        sym = lvl;
      end else if (pos < 288 + 16382) begin
        for (j = 0; j < 2; j = j + 1) begin
          fb = ^(pr & tapm);
          pr = {pr[11:0], fb};
          if (j == 0) a_bit = fb; else b_bit = fb;
        end
        g = (a_bit == 1'b0) ? (b_bit ? 2'd1 : 2'd0) : (b_bit ? 2'd2 : 2'd3);
        if (fmode == 2'd0) sym = a_bit ? 2'd3 : 2'd0;
        else if (fmode == 2'd2) sym = g;
        else begin sym = g - pv; pv = sym; end
        if (fault == 8'd193 && WHO == 0 && frames == 3 && pos == 288 + 100) sym = sym + 2'd1;
      end else begin
        sym = 2'd0;
        if (fault == 8'd194 && WHO == 0 && frames == 3 && pos == FUI - 1) sym = 2'd3;
      end
      tx_sym <= sym;
      pos = pos + 1;
      if (pos == FUI) begin
        pos = 0;
        frames <= frames + 1;
        if (frames + 1 >= FRAMES) done <= 1'b1;
      end
    end
  end
endmodule
