// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference transmitter at the byte-wide GMII (IFK = 0, Clause 35) or nibble-wide MII (IFK = 1, Clause 22): sends the frames of station A of the schedule
// (tools/eth/sched.txt, via eth_sched.svh) with TX_EN / TX_ER / TXD launched `dly` ps after each rising edge of the clock (plusarg +TX_DLY_PS, default 2000 ps for GMII,
// 10000 ps for MII), a gap of 96 bit times (12 octets) between frames, nibbles low first on the MII (22.2.3.2.1). It is also the PHY side of the receive pins (RX_DV / RX_ER /
// RXD) when the testbench wires it to an RX monitor. Needs a clock that is slower than 2 x dly.
//
//   +FAULT=n  (the rule it breaks, docs/ref/eth/rules.md):  26 ETH-M1 six preamble octets (frame 1)    27 ETH-M9 gap of 11 octets before frame 2
//        28 ETH-G6 / ETH-I5  TX_ER pulse in the gap before frame 4        29 ETH-I4  one extra nibble after frame 4 (MII only)
`timescale 1ps/1ps

module eth_xmii_tx #(
  parameter integer IFK = 0,
  parameter integer START_DELAY = 20,
  parameter integer PTPK = 0,            // 1: the PTP schedule [PM] (one-step and two-step Sync, Follow_Up)
  parameter integer PERIOD_PS = 8000,    // clock period, for the timestamp point of a PTP message
  parameter integer RXS = 0              // 1: the pins are judged as MII receive pins (RX_DV / RX_ER / RXD): the default launch delay of a seed stays within 10 .. 30 ns
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic [7:0] fault,
  output logic       en,
  output logic       er,
  output logic [7:0] d,
  output logic       done
);
  localparam integer STA = 0;
  localparam integer UPO = (IFK == 0) ? 1 : 2;   // clock periods per octet
  `include "eth_sched.svh"
  `include "eth_frame.svh"

  integer dly;
  integer nxt, u, total, gap_left, cyc, o;
  reg active;
  reg nen, ner;
  reg [7:0] nd;
  integer k;

  initial begin
    if (!$value$plusargs("SEED=%d", seed)) seed = 0;
    // default launch delay: seed 0 the fixed value; a seed picks one inside the legal window (GMII 0.5 .. 5.5 ns, MII transmit 0 .. 25 ns, MII receive 10 .. 30 ns)
    dly = (IFK == 0) ? 2000 : 10000;
    if (seed != 0) dly = (IFK == 0) ? 500 + (seed * 977) % 5001 : (RXS != 0 ? 10000 + (seed * 7919) % 20001 : 1 + (seed * 7919) % 25000);
    if ($value$plusargs("TX_DLY_PS=%d", k)) dly = k;
    sched_load(PTPK != 0 ? 4 : 0);
    nxt = 0; u = 0; total = 0; gap_left = 0; cyc = 0; active = 0; done = 1'b0;
    en = 1'b0; er = 1'b0; d = 8'h00;
  end

  always @(posedge clk) begin
    nen = 1'b0; ner = 1'b0; nd = 8'h00;
    if (rst_n) begin
      if (!active && gap_left == 0 && nxt < s_n && fault == 8'd62 && s_kind[nxt] == "U") nxt = nxt + 1;   // no Follow_Up after the two-step Sync
      cyc = cyc + 1;
      if (!active) begin
        if (gap_left > 0) begin
          gap_left = gap_left - 1;
          if (fault == 8'd28 && nxt == 4 && gap_left == 5) ner = 1'b1;
        end else if (nxt < s_n && cyc >= START_DELAY + (seed * 3) % 9) begin
          build_frame(nxt);
          // the timestamp point of a PTP message is the first symbol after the SFD: octet 8, sampled by the monitor one clock after the first octet is launched
          if (fb_ptp != 8'h00) ptp_patch($time + PERIOD_PS * (1 + 8 * UPO));
          if (fault == 8'd26 && nxt == 1) begin
            for (k = 0; k < fb_len - 1; k = k + 1) fb[k] = fb[k + 1];
            fb_len = fb_len - 1;
          end
          total = fb_len * UPO;
          if (fault == 8'd29 && IFK == 1 && nxt == 4) total = total + 1;
          active = 1; u = 0;
        end
      end
      if (active) begin
        o = u / UPO;
        if (o >= fb_len) nd = 8'h00;
        else if (IFK == 0) nd = fb[o];
        else nd = (u % 2 == 0) ? {4'h0, fb[o][3:0]} : {4'h0, fb[o][7:4]};
        nen = 1'b1;
        u = u + 1;
        if (u == total) begin
          active = 0;
          // gap: 12 octets (96 bit times) plus the schedule's extra, one octet shorter for the injected gap defect
          gap_left = (12 + s_gap[nxt] + ((seed == 0 || fault == 8'd27) ? 0 : (seed * (nxt + 1) * 7) % 9) - ((fault == 8'd27 && nxt == 2) ? 1 : 0)) * UPO;
          nxt = nxt + 1;
          if (nxt >= s_n) done = 1'b1;
        end
      end
    end
    #(dly);
    en = nen; er = ner; d = nd;
  end
endmodule
