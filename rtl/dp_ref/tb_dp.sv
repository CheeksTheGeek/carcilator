// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-DP testbench: the RTL DisplayPort source (dp_src.sv: AUX master, link training, SST video of a test pattern) <-> the DisplayPort sink and checker (dp_sink, a Carcilator
// foreign module of crates/dp-carc). The sink answers on AUX, observes the main link at the logical-symbol level, receives the video frames and compares them bit-exactly with the
// test pattern; the rule checker watches AUX, HPD and the main link.
//   +FAULT=n         source fault (see the header of dp_src.sv)       +DP_SINKFAULT=n   sink fault (crates/dp/src/sink.rs SinkFault, 1-based)
//   +DP_SBFAULT=n    sideband device defect (crates/dp/src/sbdev.rs SbFault, 1-based)
//   +DP_SETTLE=n     us to keep running after the first violation (default 1500)   +DP_QUIET   +DP_IRQ=us +DP_IRQW=us   +DP_SLOWREPLY   +DP_HPDGLITCH
// Output: "DP E2E PASS" or "DP E2E FAIL ..." and "DP RULES <ids>" (printed by the foreign module, which then calls $finish); a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer LANES     = 4;
  parameter integer CODING    = 0;          // 0: 8b/10b, 1: 128b/132b
  parameter integer RATE      = 30;         // LINK_BW_SET the source drives (06h 0Ah 14h 1Eh); 128b/132b: 1 (UHBR10), 2 (UHBR20), 4 (UHBR13.5)
  parameter integer SYM_PS    = 3704;       // lclk period in ps: 6173 (RBR) 3704 (HBR) 1852 (HBR2) 1235 (HBR3); 128b/132b: 3200 (10 Gbps) 2370 (13.5) 1600 (20)
  parameter integer SINK_RATE = 30;
  parameter integer SINK_LANES = 4;
  parameter integer CR_MAX_RATE = 30;
  parameter integer EQ_MAX_RATE = 30;
  parameter integer EQ_MAX_LANES = 4;
  parameter integer NEED_VS   = 1;
  parameter integer NEED_PE   = 1;
  parameter integer RD_INTERVAL = 0;
  parameter integer DPCD_REV  = 20;         // DPCD revision of the sink (0x14); 17 (0x11) with ENH_FRAME = 0: a DisplayPort 1.1 sink, the source then uses the default (single symbol) framing
  parameter integer ENH_FRAME = 1;          // ENHANCED_FRAME_CAP of the sink
  parameter integer TPS3      = 1;
  parameter integer TPS4      = 1;
  parameter integer FRAMES    = 3;
  parameter integer HPD_US    = 200;
  parameter integer REPLY_US  = 60;
  parameter integer IDLE_SYNCS = 1000;
  parameter integer RATES128  = 7;
  parameter integer IDLE_LEN  = 8192;
  parameter integer SDP       = 0;          // 1: the source sends a secondary data packet per frame (4 lanes)
  parameter integer MST       = 0;          // 1: two MST streams after training (sideband, VC payload table, ACT, time slots)
  parameter integer PROBE     = 0;         // 1: the source probes the DPCD (read-only write, unsupported read, SINK_COUNT read)
  parameter integer VIDEO     = 0;         // 1 (CODING = 1): the source sends 128b/132b Link Layer frames of video after training; the sink compares every frame bit-exactly
  parameter integer VSLOTS    = 32;        // time slots of that stream per MTP
  parameter integer LFRAMES   = 3;         // Link Layer frames the sink verifies before PASS
  parameter integer FEC       = 0;         // 1 (8b/10b): the source sends 10-bit code groups with the FEC of DP2 3.5.1.5; the sink checks parity, FEC_PM and the sequences
  parameter integer FECBLKS   = 512;       // interleaved FEC blocks before FEC_DECODE_DIS
  parameter integer MSTVID    = 0;         // 1 (MST = 1): the VC payloads carry video
  parameter integer MSTECF    = 0;         // MST: ECFs (1: fixed location, 2: and in front of the ACT)
  parameter integer FEC128    = 0;         // 1 (CODING = 1): the 128b/132b stream after training is RS(198,194) framed and pre-coded (32 serial bits per lane per clock)
  parameter integer MSTMTPS   = 300;       // verified MTPs before PASS
  parameter integer LTTPR     = 0;         // LTTPRs in the chain between the source (LTTPR-aware when > 0) and the sink; 0: none
  parameter integer LTTPR_US  = 100;       // AUX delay every repeater adds (us)
  parameter integer LTTPR_RDI = 0;         // TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx of every repeater (4 ms units)
  parameter integer MSTB      = 0;         // MST = 1: the DPRX is a branch device with two downstream ports (the sink models the branch, README section 29)
  parameter integer PR        = 0;         // 8b/10b with FEC = 1: Panel Replay (README section 28)
  parameter integer VTOT      = 9;         // lines of a frame
  parameter integer PWR       = 0;         // 8b/10b: the source sleeps the DPRX (1: D3, 2: D3 with the AUX block powered) and wakes it again
  parameter integer HWP       = 32;        // pixels per active line of the 8b/10b video
  parameter integer VHP       = 6;         // active lines per frame
  parameter integer VALIDP    = 20;        // valid symbols per 32-symbol transfer unit
  parameter integer HBLK      = 40;        // dummy symbols after the VB-ID
  parameter integer SBM       = 0;         // MST = 1: the source runs the sideband program (crates/dp/src/sbdev.rs, rtl/dp_ref/sb_rom.svh) before the allocations
  parameter integer ILACE     = 0;         // 8b/10b interlaced video: 1 odd, 2 even number of lines per frame
  parameter integer PWRGRANT  = 0;         // PWR: the wake timeout requests are read and granted
  parameter integer WAKE_US   = 900;       // time (us) the DPRX needs to wake its AUX block (+DP_WAKE_US overrides)
  parameter integer LTTPR_WAKE = 0;        // EXTENDED_WAKE_TIMEOUT_REQUEST of every LTTPR (10 ms units, at most 5)
  parameter longint WATCH_CYC = 400000000;

  logic lclk = 1'b0;
  always begin
    #(SYM_PS / 2) lclk = 1'b1;
    #(SYM_PS - SYM_PS / 2) lclk = 1'b0;
  end

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire ml_on;
  wire [31:0] ml_d, ml_w0, ml_w1, ml_w2, ml_w3;
  wire [3:0] ml_k, ml_cdiv;
  wire [15:0] ml_cdi;
  wire [39:0] ml_c;
  wire ml_cv;
  wire [31:0] ml_sb0, ml_sb1, ml_sb2, ml_sb3;
  wire ml_sbv, ml_wv;
  wire [15:0] tx_vs, tx_pe;
  wire mst_mtp;
  wire aux_o, aux_oe, aux_rx, aux_rx_oe, hpd, failed;

  dp_sink #(.LANES(LANES), .CODING(CODING), .SINK_RATE(SINK_RATE), .SINK_LANES(SINK_LANES), .CR_MAX_RATE(CR_MAX_RATE), .EQ_MAX_RATE(EQ_MAX_RATE), .EQ_MAX_LANES(EQ_MAX_LANES),
            .NEED_VS(NEED_VS), .NEED_PE(NEED_PE), .RD_INTERVAL(RD_INTERVAL), .DPCD_REV(DPCD_REV), .ENH_FRAME(ENH_FRAME), .TPS3(TPS3), .TPS4(TPS4), .FRAMES(FRAMES), .HPD_US(HPD_US), .REPLY_US(REPLY_US),
            .IDLE_SYNCS(IDLE_SYNCS), .RATES128(RATES128), .SDP(SDP), .MST(MST), .VIDEO(VIDEO), .VSLOTS(VSLOTS), .LFRAMES(LFRAMES), .FEC(FEC), .FECBLKS(FECBLKS), .FEC128(FEC128), .LTTPR(LTTPR), .LTTPR_US(LTTPR_US), .LTTPR_RDI(LTTPR_RDI), .MSTVID(MSTVID), .MSTMTPS(MSTMTPS), .PWR(PWR), .WAKE_US(WAKE_US), .LTTPR_WAKE(LTTPR_WAKE), .PR(PR), .VTOT(VTOT), .MSTB(MSTB), .HWP(HWP), .VHP(VHP), .ILACE(ILACE), .SBM(SBM)) sink (
    .lclk(lclk), .ml_on(ml_on), .ml_d(ml_d), .ml_k(ml_k), .ml_w0(ml_w0), .ml_w1(ml_w1), .ml_w2(ml_w2), .ml_w3(ml_w3), .ml_cdi(ml_cdi), .ml_cdiv(ml_cdiv), .ml_c(ml_c), .ml_cv(ml_cv),
    .ml_sb0(ml_sb0), .ml_sb1(ml_sb1), .ml_sb2(ml_sb2), .ml_sb3(ml_sb3), .ml_sbv(ml_sbv), .ml_wv(ml_wv),
    .tx_vs(tx_vs), .tx_pe(tx_pe), .mst_mtp(mst_mtp), .aux_tx(aux_o), .aux_tx_oe(aux_oe), .aux_rx(aux_rx), .aux_rx_oe(aux_rx_oe), .hpd(hpd));

  dp_src #(.LANES(LANES), .CODING(CODING), .MAXRATE(RATE), .SYM_PS(SYM_PS), .IDLE_LEN(IDLE_LEN), .SDP(SDP), .MST(MST), .PROBE(PROBE), .VIDEO(VIDEO), .VSLOTS(VSLOTS), .FEC(FEC), .FECBLKS(FECBLKS), .FEC128(FEC128), .LTTPR(LTTPR), .MSTVID(MSTVID), .MSTECF(MSTECF), .PWR(PWR), .PWRGRANT(PWRGRANT), .PR(PR), .VTOT(VTOT), .MSTB(MSTB), .HWP(HWP), .VHP(VHP), .VALIDP(VALIDP), .HBLK(HBLK), .ILACE(ILACE), .SBM(SBM)) src (
    .lclk(lclk), .fault(fault), .hpd(hpd), .ml_on(ml_on), .ml_d(ml_d), .ml_k(ml_k), .ml_w0(ml_w0), .ml_w1(ml_w1), .ml_w2(ml_w2), .ml_w3(ml_w3), .ml_cdi(ml_cdi), .ml_cdiv(ml_cdiv), .ml_c(ml_c), .ml_cv(ml_cv),
    .ml_sb0(ml_sb0), .ml_sb1(ml_sb1), .ml_sb2(ml_sb2), .ml_sb3(ml_sb3), .ml_sbv(ml_sbv), .ml_wv(ml_wv),
    .tx_vs(tx_vs), .tx_pe(tx_pe), .mst_mtp(mst_mtp), .aux_o(aux_o), .aux_oe(aux_oe), .aux_i(aux_rx), .aux_ie(aux_rx_oe), .failed(failed));

  longint cycles = 0;
  always @(posedge lclk) begin
    cycles <= cycles + 1;
    if (failed) begin
      $display("DP E2E FAIL: the source gave up (training failed or an AUX request got no reply)");
      $finish;
    end
    if (cycles == WATCH_CYC) begin
      $display("DP E2E FAIL: watchdog (%0d cycles) without the run ending", WATCH_CYC);
      $finish;
    end
  end
endmodule
