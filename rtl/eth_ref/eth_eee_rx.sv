// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the LPI receive state diagram of the 10GBASE-R PCS (IEEE 802.3-2022 49.2.13.3.1 Figure 49-13 with Table 49-3 and Clause 78), written from the clause
// independently of crates/eth: ACTIVE (rx_lpi_active false), SLEEP (LPI blocks received), QUIET (the signal went away: rx_mode QUIET, block_lock false allowed), WAKE (energy returns),
// WTF (wake time fault: TWR, 11.5 us, passed without lock) and LINK_FAIL (TQR, 2 to 3 ms, in SLEEP without energy or in QUIET, or TWTF, 10 ms, in WTF). One evaluation per clock (a block time
// of 6.4 ns); the outputs are the effect of the inputs of the clock before.
//
//   +TQR_PS=n +TWR_PS=n +TWTF_PS=n (the timers, default 2 ms, 11.5 us, 10 ms)   +FAULT=n  230 ETH-E7 QUIET is not left when energy returns
`timescale 1ps/1ps

module eth_eee_rx (
  input  logic       clk,
  input  logic [7:0] fault,
  input  logic       energy,
  input  logic       lock,
  input  logic       li,
  input  logic       other,
  output logic       lpi_active,
  output logic       quiet,
  output logic       block_lock
);
  // 0 ACTIVE, 1 SLEEP, 2 QUIET, 3 WAKE, 4 WTF, 5 LINK_FAIL
  reg [2:0] st;
  reg [2:0] ns;
  longint tqr, twr, twtf, entered, now_t, lv;
  initial begin
    tqr = 64'd2000000000; twr = 64'd11500000; twtf = 64'd10000000000; entered = 0; st = 3'd0; lpi_active = 1'b0; quiet = 1'b0; block_lock = 1'b1;
    if ($value$plusargs("TQR_PS=%d", lv)) tqr = lv;
    if ($value$plusargs("TWR_PS=%d", lv)) twr = lv;
    if ($value$plusargs("TWTF_PS=%d", lv)) twtf = lv;
  end
  always @(posedge clk) begin
    now_t = $time;
    ns = st;
    case (st)
      3'd0: begin
        block_lock <= lock;
        if (lock && li) ns = 3'd1;
      end
      3'd1: begin
        if (lock && other) ns = 3'd0;
        else if ((now_t - entered >= tqr) && !energy) begin ns = 3'd5; block_lock <= 1'b0; end
        else if (!lock && (now_t - entered < tqr)) ns = 3'd2;
      end
      3'd2: begin
        if (energy && fault != 8'd230) ns = 3'd3;
        else if (now_t - entered >= tqr) begin ns = 3'd5; block_lock <= 1'b0; end
      end
      3'd3: begin
        if (lock && other) ns = 3'd0;
        else if (lock && li) ns = 3'd1;
        else if (now_t - entered >= twr) ns = 3'd4;
      end
      3'd4: begin
        if (lock && other) ns = 3'd0;
        else if (lock && li) ns = 3'd1;
        else if (now_t - entered >= twtf) begin ns = 3'd5; block_lock <= 1'b0; end
      end
      default: begin block_lock <= 1'b0; ns = 3'd0; end
    endcase
    if (ns != st) entered = now_t;
    st <= ns;
    lpi_active <= (ns != 3'd0);
    quiet <= (ns == 3'd2);
  end
endmodule
