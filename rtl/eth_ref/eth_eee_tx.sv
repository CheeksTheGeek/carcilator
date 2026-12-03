// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the LPI transmit state diagram of the 10GBASE-R PCS (IEEE 802.3-2022 49.2.13.3.1, Figure 49-12; the scrambler bypass state is not implemented:
// scr_bypass_enable = FALSE): TX_ACTIVE (idle blocks), TX_SLEEP (LPI blocks while LPI is requested, timer TSL), TX_QUIET (tx_mode QUIET, nothing is sent, timer TQL), TX_ALERT (tx_mode
// ALERT, timer T1U), TX_WAKE (tx_mode DATA, LPI blocks while LPI is requested, timer TWL, then TX_ACTIVE or, with LPI still requested, TX_SLEEP: the refresh). One block per clock of
// 6.4 ns; the timers are given in clocks (TSL = 781 is 4.998 us, TQL = 273438 is 1.75 ms, T1U = 188 is 1.203 us, TWL = 1719 is 11.0016 us). The blocks are the Clause 49 control
// block 0x1E with eight idle codes 0x00 or eight LPI codes 0x06, scrambled with 1 + x^39 + x^58 (the scrambler only advances when a block is sent).
//
//   +TSL=n +TQL=n +T1U=n +TWL=n override the timer parameters (clocks)
//   +FAULT=n  120 ETH-E5 TX_QUIET goes straight to TX_WAKE (no alert)   121 ETH-E6 an LPI block is sent after the request ended   122 ETH-E5 tx_mode DATA is reported in TX_QUIET
//             123 ETH-E6 idle blocks are sent in TX_SLEEP although LPI is requested
`timescale 1ps/1ps

module eth_eee_tx #(
  parameter int TSL = 781,
  parameter int TQL = 273438,
  parameter int T1U = 188,
  parameter int TWL = 1719
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic        lpi_req,
  output logic [2:0]  st,
  output logic [1:0]  mode,
  output logic [1:0]  hdr,
  output logic [63:0] data,
  output logic        valid
);
  reg [57:0] s;
  reg [63:0] p, sc;
  integer cnt, k, nblk;
  reg lpi_blk, sending;
  reg [2:0] state;
  reg [1:0] md;
  integer tsl_v, tql_v, t1u_v, twl_v;

  initial begin
    tsl_v = TSL; tql_v = TQL; t1u_v = T1U; twl_v = TWL;
    if ($value$plusargs("TSL=%d", tsl_v)) begin end
    if ($value$plusargs("TQL=%d", tql_v)) begin end
    if ($value$plusargs("T1U=%d", t1u_v)) begin end
    if ($value$plusargs("TWL=%d", twl_v)) begin end
    s = 58'h155555555555555;
    state = 3'd0; st = 3'd0; mode = 2'd0; hdr = 2'b01; data = 64'h0; valid = 1'b0; cnt = 0; nblk = 0;
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      state = 3'd0; st <= 3'd0; mode <= 2'd0; valid <= 1'b0; cnt = 0;
    end else begin
      st <= state;
      sending = (state == 3'd0 || state == 3'd1 || state == 3'd4);
      lpi_blk = lpi_req && (state == 3'd1 || state == 3'd4);
      if (fault == 8'd123 && state == 3'd1) lpi_blk = 1'b0;
      if (fault == 8'd121 && state == 3'd0 && nblk == 150 && !lpi_req) lpi_blk = 1'b1;
      md = (state == 3'd2) ? 2'd1 : (state == 3'd3) ? 2'd2 : 2'd0;
      if (fault == 8'd122 && state == 3'd2) md = 2'd0;
      // state transitions (Figure 49-12), evaluated once per block time
      case (state)
        3'd0: if (lpi_req) begin state = 3'd1; cnt = 0; end
        3'd1: begin
          cnt = cnt + 1;
          if (!lpi_req) begin state = 3'd0; end
          else if (cnt >= tsl_v) begin state = 3'd2; cnt = 0; end
        end
        3'd2: begin
          cnt = cnt + 1;
          if (cnt >= tql_v || !lpi_req) begin
            if (fault == 8'd120) begin state = 3'd4; end else state = 3'd3;
            cnt = 0;
          end
        end
        3'd3: begin
          cnt = cnt + 1;
          if (cnt >= t1u_v) begin state = 3'd4; cnt = 0; end
        end
        default: begin
          cnt = cnt + 1;
          if (cnt >= twl_v) begin state = lpi_req ? 3'd1 : 3'd0; cnt = 0; end
        end
      endcase
      mode <= md;
      valid <= sending;
      if (sending) begin
        p = 64'h1E;
        for (k = 0; k < 8; k = k + 1) p[8 + 7 * k +: 7] = lpi_blk ? 7'h06 : 7'h00;
        for (k = 0; k < 64; k = k + 1) begin
          sc[k] = p[k] ^ s[38] ^ s[57];
          s = {s[56:0], sc[k]};
        end
        hdr <= 2'b01;
        data <= sc;
        nblk = nblk + 1;
      end
    end
  end
endmodule
