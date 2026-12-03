// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A DisplayPort source (DPTX) for the E2E runs: an AUX_CH master (Manchester-II line coding, native transactions, retry on a missing reply, defer handling), the 8b/10b link
// training of DP2 3.5.1.2 (clock recovery with TPS1, channel equalization with TPS2 / TPS3 / TPS4, adjust requests, rate fallback) and the SST video stream of a test pattern at
// the logical-symbol level (BE, pixel data in transfer units with FS / FE stuffing, BS sequence, VB-ID / Mvid / Maud, the MSA packet in the vertical blanking period, per-lane
// scrambler, two-symbol lane skew, Idle Pattern). The test pattern, the video timing (32 x 6 active, 48 x 9 total) and the framing are those of crates/dp/src/ml.rs.
// With CODING = 1 it runs the 128b/132b flow of DP2 3.5.2.16 instead (128b/132b_TPS1, 128b/132b_TPS2, then the 128b/132b idle stream), see the second half of this file.
//
// +fault codes (input `fault`), each one defect that exactly one rule of crates/dp must report:
//   1 TRAINING_PATTERN_SET written without the lane settings (DP-L1)    2 training starts at voltage swing 1 (DP-L3)     3 status read 10 us after TPS1 (DP-L4)
//   4 status read 10 us after TPS2/3/4 (DP-L5)   5 wrong SCRAMBLING_DISABLE bit (DP-L12)   6 TRAINING_PATTERN_SET not cleared (DP-L13)   7 no ENHANCED_FRAME_EN (DP-D5)
//   8 TPS2 used although TPS4 is supported (DP-L11)   9 capability field not read (DP-H3)   10 LINK_BW_SET 0Bh (DP-D4)   11 MAX_SWING_REACHED set at swing 2 (DP-L7)
//   16 BS sequence BS BF BS BS (DP-M2)   17 VB-ID reserved bit (DP-M5)   18 no SR at the first BS sequence (DP-M6)   19 dummy symbol 5Ah (DP-M7)   21 BE in a blank line (DP-M9)
//   22 MSA packet one row short (DP-M11)   23 idle BS spacing 4096 (DP-M12)   24 SS without SE (DP-M13)   25 SR every 100th BS (DP-M6)   26 reserved K28.4 (DP-M1)
//   27 BE of lane 1 missing in line 1 (DP-M3)
//   32 AUX request with a 20 zero preamble (DP-A2)   33 AUX request without STOP (DP-A4)   34 AUX request at 1.4 us per bit (DP-A1)
//   128b/132b video (VIDEO = 1): 64 LLCP data symbol 0 bit 7 set (DP-V1)   65 non-zero data link symbol in an unallocated time slot (DP-V2)   66 last pixel data symbol of lane 0 of every
//   line has byte 3 changed (DP-V3)   68 VB-ID of line 0 with bit 8 set (DP-V4)   69 SDP RS(15,13) parity position non-zero (DP-V5)   70 AFREQ 2 % off, 71 VFREQ 2 % off (DP-V6)
//   72 type vector of one super symbol that starts with a control symbol claims the next data symbol is control too (DP-G6)   73 CDI 0 on one super symbol that starts with a control
//   symbol (DP-G4)   74 byte 1 of the first symbol of the first super symbol of four control symbols is wrong (DP-G5)   75 lane 1 carries a data symbol in an Active Video Fill cycle (DP-G11)
//   link maintenance (+DP_IRQ, +DP_LOSS): 160 a lost lock is not answered with a new training (DP-H6)   161 the link is trained again although every lock is set (DP-H6)   162 the status read follows the IRQ_HPD after 101 ms (DP-H5)
//   power states (PWR != 0): 130 SET_POWER_STATE written with 03h (DP-W1)   131 the wake write is not retried: another transaction first (DP-W2)   133 the extended wake timeout is granted without a
//   request read (DP-W4)   134 the transmitter keeps sending the stream through the sleep and the wake, no link training after it (DP-W5)
//   Panel Replay (PR = 1): 140 PR entered without FEC (DP-P3)   142 the entry VSC SDP in the horizontal blanking of an active line (DP-P4)   143 the entry VSC SDP 3 lines before the first active line (DP-P4)
//   144 the entry VSC SDP names a partial region (DP-P5)   145 the SU VSC SDP ends 25 symbols (93 ns) before the BE of the region's first line (DP-P6)   146 a CRC VSC SDP before the first active frame (DP-P7)
//   147 SU region of width 6 (DP-P1)   148 reserved bit 4 of DB1 in a CRC VSC SDP (DP-P1)   149 enabled without reading the capability (DP-P2)   150 configuration and enable in one write (DP-P2)
//   151 enabled after the link training (DP-P2)
//   128b/132b RS(198,194) FEC (FEC128 = 1): 90 one parity bit of block 20 flipped (DP-F12)   91 the encoder of block 20 works on inverted CDIs (DP-F12)   92 padded bits 0010b in block 20 (DP-F13)
`timescale 1ps/1ps

module dp_src #(
  parameter integer LANES   = 4,
  parameter integer CODING  = 0,
  parameter integer MAXRATE = 30,        // highest LINK_BW_SET the source drives (0x06 / 0x0a / 0x14 / 0x1e; 128b/132b: 1, 2, 4)
  parameter integer SYM_PS  = 3704,      // period of lclk in ps
  parameter integer IDLE_LEN = 8192,     // Idle Pattern BS interval
  parameter integer MST     = 0,         // 1: after link training two MST streams (VC payloads 1 and 2): sideband ALLOCATE_PAYLOAD, VC payload ID table, ACT, time slot stream on lane 0
  parameter integer SDP     = 0,        // 8b/10b, 1 / 2 / 4 lanes (3: as 2, and an Audio_Stream SDP in every active line, an AVI InfoFrame SDP in the line VH + 3; VTOT >= VH + 4): 1: an Audio INFOFRAME SDP in the blanking line after the MSA line; 2: an Audio_TimeStamp SDP there and the INFOFRAME SDP in the next line
  parameter integer PROBE   = 0,        // 1: three DPCD probes after the capability read (write to the read-only field, read of an unsupported address, read of SINK_COUNT)
  parameter integer VIDEO   = 0,        // 1 (CODING = 1): after training the 128b/132b Link Layer frames of one 8 bpc RGB stream (crates/dp/src/v128.rs) are sent in the idle stream's place
  parameter integer VSLOTS  = 32,       // time slots (link symbol cycles per MTP) of that stream
  parameter integer FEC     = 0,        // 1 (8b/10b): the 10-bit code groups go out on ml_c with the FEC of DP2 3.5.1.5 (FEC_READY, FEC_DECODE_EN, RS(254,250) blocks, FEC_DECODE_DIS)
  parameter integer FECBLKS = 512,      // interleaved FEC blocks sent before FEC_DECODE_DIS (a multiple of 256, 128 on one lane)
  parameter integer LTTPR   = 0,        // 1: the source is LTTPR-aware (DP2 3.6): recognition at F0000h, Non-transparent mode, every link trained in turn from the DPTX side
  parameter integer MSTVID  = 0,        // 1 (MST = 1): the two VC payloads carry video (crates/dp/src/mstvid.rs) instead of the counter pattern
  parameter integer MSTECF  = 0,        // MST: 1 four ECFs in the fixed location of every Link Frame, 2 and in front of the ACT as well (DP2 2.6.11.1)
  parameter integer PWR     = 0,        // 8b/10b: 1: after the stream has run, SET_POWER_STATE D3 (02h), 2: D3 with the AUX block powered (05h); 200 us later the wake write (01h, retried) and a new link training (DP2 5.1.5, 5.2.5)
  parameter integer MSTB    = 0,        // MST = 1: the device behind the DPTX is a branch device (crates/dp/src/branch.rs): after the two ALLOCATE_PAYLOAD messages a third sideband message goes to a device behind the branch (LCT 3, RAD 2.2, DP2 2.14.5)
  parameter integer PR      = 0,        // 8b/10b with FEC = 1: Panel Replay (DP2 2.17): PANEL REPLAY enable before the training, after FEC_DECODE_EN VSC SDPs (crates/dp/src/pr.rs) enter PR with a full frame, send a CRC, a no-update frame, a selective update and exit
  parameter integer VTOT    = 9,        // lines of a frame (a Panel Replay run needs a vertical blanking period of at least 50 us)
  parameter integer PWRGRANT = 0,       // 1 (PWR != 0): read the DPRX / LTTPR wake timeout requests and grant them (00119h bit 0, F0005h bit 7) before the sleep (DP2 5.2.5.1.1, 3.6.10.3)
  parameter integer HWP     = 32,       // pixels of an active line (8b/10b video; the MSA packet describes them)
  parameter integer VHP     = 6,        // active lines of a frame (VTOT counts all lines: VTOT >= VHP + 1)
  parameter integer VALIDP  = 20,       // valid symbols per 32-symbol transfer unit (the rest is stuffing; fault 170: 32, no stuffing); 31: one stuffing symbol (FE alone)
  parameter integer SBM     = 0,        // MST = 1: after MSTM_CTRL the sideband program of crates/dp/src/sbdev.rs (rtl/dp_ref/sb_rom.svh) runs before the ALLOCATE_PAYLOAD messages
  parameter integer ILACE   = 0,        // 8b/10b video: 1 interlaced with an odd number of lines per frame (top field VTOT lines, bottom VTOT + 1), 2 even (DP2 2.2.4.2; VHP active lines per field)
  parameter integer HBLK    = 40,       // dummy symbols after the VB-ID of a line (56 with SDP != 0 of the default build: the larger of the two)
  parameter integer FEC128  = 0         // 1 (CODING = 1): after link training the RS(198,194) FEC framer of DP2 3.5.2.11 puts the lane streams out as 32 serial bits per lane per clock (ml_sb0..3) with the pre-coding of 3.5.2.12
) (
  input  wire        lclk,
  input  wire [7:0]  fault,
  input  wire        hpd,
  output wire        ml_on,
  output reg  [31:0] ml_d,
  output reg  [3:0]  ml_k,
  output reg  [31:0] ml_w0, ml_w1, ml_w2, ml_w3,
  output reg  [15:0] ml_cdi,
  output reg  [3:0]  ml_cdiv,
  output reg  [39:0] ml_c,                  // FEC = 1: the 10-bit code group of lane q in bits 10 q + 9 : 10 q (after the FEC encoder and the lane skew)
  output reg         ml_cv,                 // FEC = 1: the main link carries code groups
  output reg  [31:0] ml_sb0, ml_sb1, ml_sb2, ml_sb3,   // FEC128 = 1: 32 serial bits of lane q (bit 0 first), pre-coded, RS(198,194) framed
  output reg         ml_sbv,                // FEC128 = 1: ml_sb0..3 carry bits (the word port ml_w0..3 does not)
  output reg         ml_wv,                 // FEC128 = 1: the word port ml_w0..3 carries a link symbol (training patterns)
  output reg  [15:0] tx_vs,                 // four bits per lane (8b/10b: the voltage swing level in bits 1:0; 128b/132b: the TX FFE preset)
  output reg  [15:0] tx_pe,
  output reg         mst_mtp,               // MST: the first time slot (MTP header) of an MTP is on lane 0 in this cycle
  output reg         aux_o,
  output reg         aux_oe,
  input  wire        aux_i,
  input  wire        aux_ie,
  output reg         failed
);
  reg         ml_on8, ml_on128;
  assign ml_on = ml_on8 | ml_on128;
  localparam integer US   = (1000000 + SYM_PS - 1) / SYM_PS;   // cycles per us (rounded up: waits are never short)
  localparam integer HALF = (500000 + SYM_PS / 2) / SYM_PS;    // cycles per Manchester half bit (0.5 us)

  // ---------------------------------------------------------------------------------------------------------------------------------
  // AUX_CH master
  // ---------------------------------------------------------------------------------------------------------------------------------
  reg         op_go;
  reg  [3:0]  op_cmd;
  reg  [19:0] op_addr;
  reg  [4:0]  op_n;               // bytes 1..16
  reg  [7:0]  op_wd [0:15];
  reg         op_done;
  reg         op_ack;
  reg  [7:0]  op_rd [0:15];
  reg  [4:0]  op_rn;
  reg  [3:0]  op_first;           // 1: the first request after the hot plug (reply timeout 3.2 ms)
  reg         op_wake;            // 1: the wake write of the power-saving state: retried until the wake timeout of DP2 5.2.5.1.1 / 3.6.10.3 has run out (up to 100 ms + 50 ms per LTTPR)
  reg         op_giveup;          // fault 131: the request is given up after the first missing reply (the DPTX turns to another transaction)

  localparam [3:0] AX_IDLE = 0, AX_TX = 1, AX_WAIT = 2, AX_RX = 3, AX_DEFER = 4, AX_RETRY = 5;
  reg  [3:0]  ax;
  reg  [7:0]  tb [0:20];
  integer     nbody;
  integer     nh;                 // halves of the request
  integer     h;
  integer     hc;
  integer     zeros;
  integer     halfc;
  integer     wt;
  integer     retries;
  reg         afault_done;
  reg         lv;
  integer     rn;
  reg         rl;
  reg [1023:0] rh;
  integer     rp;
  integer     i, j, p, bi, nbits, nb2, k;
  reg [7:0]   rb [0:20];
  reg         sync_ok;
  reg  [7:0]  bbits [0:167];

  localparam integer GAP = (100000 + SYM_PS - 1) / SYM_PS;   // at least 100 ns between the end of one transaction and the next request (the bus park is 10 ns)
  integer     gapc;
  reg         op_pend;
  initial begin gapc = 0; op_pend = 0; end

  always @(posedge lclk) begin
    op_done <= 1'b0;
    if (op_go) op_pend <= 1'b1;
    if (ax != AX_IDLE) gapc <= 0; else if (gapc < GAP) gapc <= gapc + 1;
    case (ax)
      AX_IDLE: begin
        aux_oe <= 1'b0;
        if (op_pend && gapc >= GAP) begin
          op_pend <= 1'b0;
          tb[0] <= {op_cmd, op_addr[19:16]};
          tb[1] <= op_addr[15:8];
          tb[2] <= op_addr[7:0];
          tb[3] <= {3'd0, op_n - 5'd1};
          for (i = 0; i < 16; i = i + 1) tb[4 + i] <= op_wd[i];
          nbody <= op_cmd[0] ? 4 : 4 + op_n;     // a read has no data
          retries <= 0;
          ax <= AX_RETRY;
        end
      end
      AX_RETRY: begin
        // arm the transmitter (the one-shot AUX faults strike the first request only)
        zeros <= 28;
        halfc <= HALF;
        if (!afault_done && fault == 8'd32) zeros <= 20;
        if (!afault_done && fault == 8'd34) halfc <= HALF * 14 / 10;
        nh <= 2 * ((!afault_done && fault == 8'd32) ? 20 : 28) + 8 + 16 * nbody + ((!afault_done && fault == 8'd33) ? 0 : 8);
        h <= 0;
        hc <= 0;
        ax <= AX_TX;
      end
      AX_TX: begin
        aux_oe <= 1'b1;
        if (h < nh) begin
          // level of half bit h
          if (h < 2 * zeros)              aux_o <= h[0];
          else if (h < 2 * zeros + 4)     aux_o <= 1'b1;
          else if (h < 2 * zeros + 8)     aux_o <= 1'b0;
          else if (h < 2 * zeros + 8 + 16 * nbody) begin
            bi = (h - 2 * zeros - 8) / 2;
            aux_o <= (((h - 2 * zeros - 8) % 2) == 0) ? tb[bi / 8][7 - (bi % 8)] : ~tb[bi / 8][7 - (bi % 8)];
          end else aux_o <= ((h - (2 * zeros + 8 + 16 * nbody)) < 4);
          if (hc + 1 >= halfc) begin
            hc <= 0;
            h <= h + 1;
          end else hc <= hc + 1;
        end else begin
          aux_oe <= 1'b0;
          if (!afault_done && (fault == 8'd32 || fault == 8'd33 || fault == 8'd34)) afault_done <= 1'b1;
          wt <= 0;
          rn <= 0;
          rp <= 0;
          ax <= AX_WAIT;
        end
      end
      AX_WAIT: begin
        // the reply starts within 300 us of the STOP; a missing reply is retried after at least 400 us (3.2 ms after the hot plug)
        wt <= wt + 1;
        if (aux_ie) begin
          rl <= aux_i;
          rn <= 1;
          rp <= 0;
          ax <= AX_RX;
        end else if (wt > ((op_first != 0 || lt_on) ? 3300 : 450) * US) begin
          if (op_giveup || retries >= (op_wake ? 400 : 3)) begin
            failed <= !op_giveup;
            op_done <= 1'b1;
            op_ack <= 1'b0;
            op_rn <= 0;
            ax <= AX_IDLE;
          end else begin
            retries <= retries + 1;
            op_first <= 0;
            ax <= AX_RETRY;
          end
        end
      end
      AX_RX: begin
        if (aux_ie) begin
          if (aux_i == rl) rn = rn + 1;
          else begin
            k = (rn + HALF / 2) / HALF;
            if (k < 1) k = 1;
            for (i = 0; i < k; i = i + 1) rh[rp + i] = rl;
            rp = rp + k;
            rl = aux_i;
            rn = 1;
          end
        end else begin
          // the reply is over: push the last run and decode (DP2 3.4.1)
          k = (rn + HALF / 2) / HALF;
          if (k < 1) k = 1;
          for (i = 0; i < k; i = i + 1) rh[rp + i] = rl;
          rp = rp + k;
          p = 0;
          while (p + 1 < rp && !rh[p] && rh[p + 1]) p = p + 2;
          p = p + 8;                              // the sync end (four high, four low halves)
          nbits = 0;
          while (p + 1 < rp && rh[p] != rh[p + 1] && nbits < 168) begin
            bbits[nbits] = {7'd0, rh[p]};
            nbits = nbits + 1;
            p = p + 2;
          end
          nb2 = nbits / 8;
          for (i = 0; i < 21; i = i + 1) begin
            rb[i] = 8'd0;
            for (j = 0; j < 8; j = j + 1) if (i * 8 + j < nbits) rb[i] = {rb[i][6:0], bbits[i * 8 + j][0]};
          end
          if (rb[0][1:0] == 2'd2) begin
            wt <= 0;
            ax <= AX_DEFER;                       // AUX_DEFER: try again after 500 us
          end else begin
            op_ack <= (rb[0][1:0] == 2'd0);
            op_rn <= (nb2 > 0) ? nb2 - 1 : 0;
            for (i = 0; i < 16; i = i + 1) op_rd[i] <= rb[i + 1];
            op_done <= 1'b1;
            op_first <= 0;
            ax <= AX_IDLE;
          end
        end
      end
      AX_DEFER: begin
        wt <= wt + 1;
        if (wt > 500 * US) ax <= AX_RETRY;
      end
      default: ax <= AX_IDLE;
    endcase
  end

  // ---------------------------------------------------------------------------------------------------------------------------------
  // Link training (DP2 3.5.1.2) and the main program
  // ---------------------------------------------------------------------------------------------------------------------------------
  localparam [5:0] S_PR0 = 22, S_PR1 = 23, S_PR2 = 39;
  localparam [5:0] S_RST = 0, S_HPD = 1, S_CAPS = 2, S_CAPS2 = 3, S_CFG = 4, S_CFG2 = 5, S_CFG3 = 6, S_CR0 = 7, S_CR_WAIT = 8, S_CR_RD = 9, S_CR_EVAL = 10, S_CR_FAIL = 11,
                   S_EQ0 = 12, S_EQ_WAIT = 13, S_EQ_RD = 14, S_EQ_EVAL = 15, S_EQ_DONE = 16, S_VIDEO = 17, S_OP = 18, S_FAIL = 19, S_IRQ_RD = 20, S_IRQ_W = 21,
                   S_G_RATES = 40, S_G_SEL = 41, S_G_CFGA = 42, S_G_CFGB = 43, S_G_T1 = 44, S_G_CRW = 45, S_G_CRR = 46, S_G_CRE = 47, S_G_W103 = 48, S_G_T2 = 49, S_G_EQW = 50, S_G_EQR = 51, S_G_EQE = 52, S_G_DONE = 53, S_G_FAIL = 54, S_G_NEXT = 55,
                   S_C0 = 24, S_C1 = 25, S_C2 = 26, S_C3 = 27, S_C4 = 28, S_C5 = 29, S_C6 = 30, S_C7 = 31, S_C8 = 32, S_C9 = 33, S_C10 = 34, S_C11 = 35, S_C12 = 36, S_C13 = 37, S_C14 = 38;
  localparam [6:0] S_M0 = 64, S_M1 = 65, S_M2 = 66, S_M3 = 67, S_M3W = 68, S_M4 = 69, S_M5 = 70, S_M6 = 71, S_M7 = 72, S_M8 = 73, S_M9 = 74, S_M10 = 75, S_M10W = 76,
                   S_M11 = 77, S_M12 = 78, S_M13 = 79, S_M14 = 80, S_M14W = 81, S_M15 = 82, S_M16 = 83;
  reg  [7:0]  st, ret;
  localparam [6:0] S_F0 = 88, S_F1 = 89;
  // the sideband program (SBM): operations of the ROM, see the header of rtl/dp_ref/sb_rom.svh
  localparam [7:0] S_SB0 = 128, S_SBW = 129, S_SBW2 = 130, S_SBR0 = 131, S_SBR1 = 132, S_SBR1W = 133, S_SBR2 = 134, S_SBR3 = 135, S_SBR4 = 136, S_SBR4W = 137, S_SBR5 = 138, S_SBR6 = 139;
  integer     sbi, sbk, sbl, sbo, sbt, sbn, sbpl, sbbase, sblct, sbhl, sbbl;
  reg  [7:0]  sbbit;
  reg  [25:0] sbw;
  reg         sbemt;
  `include "sb_rom.svh"
  // the variant of the ROM the fault selects: 190 .. 197 are the defects 1 .. 8 (195: the first request written 16 bytes into the buffer, 196: the ready bit of the last up request not cleared)
  function integer sbvar(input integer x);
    sbvar = (fault >= 8'd190 && fault <= 8'd197) ? fault - 189 : 0;
  endfunction
  // power states (PWR != 0): the requests read and granted, SET_POWER_STATE, the wait, the wake write with its retries, the new link training
  localparam [6:0] S_PRC0 = 122, S_PRC1 = 123, S_PRC2 = 124;
  reg         irq_lost;
  reg         pr_go, pr_late, pr_rd;
  integer     prcnt;
  // the frame of the VSC schedule (prf, counted from the first frame after pr_go), whether this line sends a VSC SDP, and its payload fields
  reg         pr_run, pr_send;
  integer     pr_off;
  integer     prf;
  reg  [7:0]  prb1;
  reg  [15:0] prx, prw, pry, prh;
  localparam [6:0] S_W0 = 112, S_W1 = 113, S_W1B = 114, S_W1C = 115, S_W2 = 116, S_W3 = 117, S_W4 = 118, S_W5 = 119, S_W6 = 120, S_W7 = 121;
  reg         pw_done, pw_try;
  integer     pwcnt;
  localparam [6:0] S_L0 = 96, S_L1 = 97, S_L2 = 98, S_L3 = 99, S_L3B = 100, S_LINIT = 101, S_LSETUP = 102, S_L4 = 103, S_L5 = 104, S_LGO = 105, S_LNEXT = 106, S_L6 = 107, S_L7 = 108;
  integer     nrep, hop;                 // LTTPRs in the chain (PHY_REPEATER_CNT), the link being trained: 0 = the DPRX, x = the link into repeater x (repeater n is nearest the DPTX)
  reg  [19:0] a_tps, a_lane, a_st;       // TRAINING_PATTERN_SET, TRAINING_LANE0_SET and the first status register of the link being trained
  reg  [4:0]  stat_n;                      // bytes of its status read (DPRX: 00202h .. 00207h = 6, repeater: F0030h .. F0034h = 5)
  reg         lt_on;                     // LTTPRs present: the AUX Reply Timeout is 3.2 ms (DP2 2.11.2)
  reg  [7:0]  lcnt;

  function integer cnt_n(input [7:0] b);
    integer k;
    begin
      cnt_n = 0;
      for (k = 1; k <= 8; k = k + 1) if ((8'h80 >> (k - 1)) == b) cnt_n = k;
    end
  endfunction
  reg  [6:0]  fec_next;
  integer     fphase, fcnt;
  reg  [7:0]  fcap;
  integer     mi;
  reg         act_req;
  reg  [7:0]  stag [0:63];
  // MST allocation: stream 1 = VC payload 1 (PBN 400, 20 time slots at HBR x 4), stream 2 = VC payload 2 (PBN 200, 10 slots); the faults 38 / 40 change what is written to the table
  localparam integer ST1 = 1;
  wire [7:0]  C1 = (fault == 8'd40) ? 8'd21 : 8'd20;
  wire [7:0]  ST2 = C1 + 8'd1 + ((fault == 8'd38) ? 8'd1 : 8'd0);
  localparam integer C2 = 10;

  // CRC-4 (x^4 + x + 1) over the first 20 bits of the three header bytes and CRC-8 (x^8 + x^7 + x^6 + x^4 + x^2 + 1) over five data bytes (DP2 2.14.3, crates/dp/src/mst.rs)
  function [3:0] crc4h(input [23:0] h);
    reg [4:0] rem;
    integer n;
    begin
      rem = 5'd0;
      for (n = 0; n < 24; n = n + 1) begin
        rem = {rem[3:0], (n < 20) ? h[23 - n] : 1'b0};
        if (rem[4]) rem = rem ^ 5'h13;
      end
      crc4h = rem[3:0];
    end
  endfunction

  function [7:0] crc8d(input [39:0] d);
    reg [8:0] rem;
    integer n;
    begin
      rem = 9'd0;
      for (n = 0; n < 48; n = n + 1) begin
        rem = {rem[7:0], (n < 40) ? d[39 - n] : 1'b0};
        if (rem[8]) rem = rem ^ 9'hd5;
      end
      crc8d = rem[7:0];
    end
  endfunction

  // the ALLOCATE_PAYLOAD sideband message `m` as nine bytes (header with LCT = LCR = 1, SMT = EMT = 1, body length 6, data, CRC-8), byte 0 in the top byte
  function [71:0] mpack(input integer m);
    reg [7:0] d0, d1, d2, d3, d4, h2, c8;
    reg [15:0] pbn;
    begin
      pbn = (m == 0) ? 16'd400 : 16'd200;
      // message 2: a request for a device behind the branch, header LCT = 3, LCR = 2, RAD = 2.2, SMT = EMT = 1, body length 2, CRC-4 6, request 01h, CRC-8 d5 (crates/dp/src/mst.rs encode)
      if (m == 2) begin mpack = {8'h32, 8'h22, 8'h02, 8'hc6, 8'h01, 8'hd5, 24'd0}; end else begin
      d0 = 8'h11; d1 = {(m == 0) ? 4'd1 : 4'd2, 4'h0}; d2 = (m == 0) ? 8'd1 : 8'd2; d3 = pbn[15:8]; d4 = pbn[7:0];
      h2 = 8'hc0 | {4'h0, crc4h({8'h11, 8'h06, 8'hc0})};
      c8 = crc8d({d0, d1, d2, d3, d4}) ^ ((fault == 8'd39) ? 8'h40 : 8'h00);
      mpack = {8'h11, 8'h06, h2, d0, d1, d2, d3, d4, c8};
      end
    end
  endfunction
  reg  [7:0]  caps [0:15];
  reg  [7:0]  bw, bwmax;
  reg         fb_eq;            // the fallback follows a failed channel equalization (lane count first, DP2 3.5.1.2.3), not a failed clock recovery (rate first, at RBR the lane count)
  initial fb_eq = 1'b0;
  integer     nl;
  reg         enh, tps3, tps4;
  // framing (DP 1.1 2.2.1.1 / 2.2.1.2): the sink's ENHANCED_FRAME_CAP selects BS BF BF BS (4 symbols) or the lone BS / SR (fault 7 leaves ENHANCED_FRAME_EN out: DP-D5, the stream
  // stays enhanced: towards a DPCD 1.2 or later sink with the capability the checker judges it as enhanced framing)
  wire        enhf = enh;
  reg  [6:0]  rdi;
  reg  [7:0]  vs, pe;               // per lane 2 bits
  reg  [7:0]  lastadj0, lastadj1;
  integer     reads, same, wcnt, wlen;
  reg  [7:0]  s202 [0:5];
  reg  [7:0]  pat;
  reg         lock;
  reg         eqok;
  integer     l;
  integer     hpd_cnt;
  reg         hpd_d;
  reg         irq_pend;
  reg  [3:0]  m_mode;                // requested main-link mode: 0 off, 1..3 TPS1..3, 4 TPS4, 5 idle, 6 video, 7 128b/132b_TPS1, 8 128b/132b_TPS2, 9 128b idle
  reg         lt_fault_one;
  reg  [7:0]  lanebyte [0:3];
  reg         first_cfg;
  reg         fall_lanes;
  integer     nlock;
  reg         maxvs;
  reg         adj_same;
  reg  [7:0]  a0, a1;
  reg  [7:0]  g_rates, gbw;
  reg         cr_seen;
  reg  [5:0]  gret;
  reg  [15:0] pre;

  function [7:0] lane_byte(input [1:0] v, input [1:0] pp);
    lane_byte = {2'd0, (pp == 2'd3), pp, (v == 2'd3), v};
  endfunction

  function [7:0] next_rate(input [7:0] b);
    next_rate = (b == 8'h1e) ? 8'h14 : (b == 8'h14) ? 8'h0a : (b == 8'h0a) ? 8'h06 : 8'h00;
  endfunction

  // the lane settings of the lanes 0..nl-1 as bytes
  task automatic set_lanes;
    integer q;
    begin
      for (q = 0; q < 4; q = q + 1) begin
        lanebyte[q] = lane_byte(vs[2 * q +: 2], pe[2 * q +: 2]);
        if (fault == 8'd11) lanebyte[q] = lanebyte[q] | 8'h04;
      end
    end
  endtask

  initial begin
    fec_st = FS_OFF; fec_pos = 0; fec_blk = 0; fec_tot = 0; fec_req = 0; fec_started = 0; fec_hold = 0; fec_done = 0; f80 = 0; f81 = 0; f82 = 0; rdq = 4'd0; rd_ll = 4'd0; ml_c = 40'd0; ml_cv = 1'b0;
    fphase = 0; fcnt = 0; fcap = 8'd0;
    nrep = 0; hop = 0; a_tps = 20'h00102; a_lane = 20'h00103; a_st = 20'h00202; stat_n = 5'd6; lt_on = 1'b0; lcnt = 8'd0;
    for (fr = 0; fr < 16; fr = fr + 1) rsr[fr] = 10'd0;
    for (fq = 0; fq < 4; fq = fq + 1) begin for (fr = 0; fr < 8; fr = fr + 1) cdly[fq][fr] = 10'd0; fcode[fq] = 10'd0; end
    fpe[0] = 0; fpe[1] = 0; fpo[0] = 0; fpo[1] = 0;
    ecf_run = 0; ecf_k = 0; mframes = 0; vidx1 = 0; vidx2 = 0; ecf_act_next = 0; f112 = 0; f113 = 0; f114 = 0; ECFW = 64'h1122334455667788;
    ml_on8 = 0; st = S_RST; ret = S_RST; ax = AX_IDLE; op_go = 0; op_done = 0; failed = 0; m_mode = 0; vs = 0; pe = 0; tx_vs = 0; tx_pe = 0; aux_o = 0; aux_oe = 0;
    mi = 0; act_req = 0; mst_mtp = 0;
    irq_lost = 0; pr_go = 0; pr_late = 0; pr_rd = 0; prcnt = 0;
    pw_done = 0; pw_try = 0; pwcnt = 0; op_wake = 0; op_giveup = 0;
    afault_done = 0; op_first = 0; hpd_cnt = 0; hpd_d = 0; irq_pend = 0; wt = 0; first_cfg = 1; retries = 0;
  end

  always @(posedge lclk) begin
    op_go <= 1'b0;
    act_req <= 1'b0;
    hpd_d <= hpd;
    if (hpd) hpd_cnt <= hpd_cnt + 1; else hpd_cnt <= 0;
    if (st == S_VIDEO && hpd_d && !hpd) irq_pend <= 1'b1;
    case (st)
      S_RST: begin
        st <= S_HPD;
        first_cfg <= 1'b1;
      end
      S_HPD: begin
        // HPD must be high (the 100 ms connect de-bounce of an implementation is scaled to 100 us here, defined here)
        if (hpd && hpd_cnt > 100 * US) begin
          op_first <= 4'd1;
          st <= (LTTPR != 0) ? S_L0 : (fault == 8'd9) ? S_CAPS2 : S_CAPS;
        end
      end
      // ---- LTTPRs (DP2 3.6.6.6.1): recognition with a 5-byte read of F0000h (fault 100: eight bytes), PHY_REPEATER_MODE 55h then AAh (101: 11h first, 102: not written)
      S_L0: begin
        op_cmd <= 4'b1001; op_addr <= 20'hf0000; op_n <= (fault == 8'd100) ? 5'd8 : 5'd5; op_go <= 1'b1; st <= S_OP; ret <= S_L1;
      end
      S_L1: begin
        nrep <= cnt_n(op_rd[2]);
        lt_on <= (cnt_n(op_rd[2]) != 0);
        st <= (cnt_n(op_rd[2]) == 0 || fault == 8'd102) ? S_CAPS : S_L2;
      end
      S_L2: begin
        op_cmd <= 4'b1000; op_addr <= 20'hf0003; op_n <= 5'd1; op_wd[0] <= (fault == 8'd101) ? 8'h11 : 8'h55; op_go <= 1'b1; st <= S_OP; ret <= S_L3;
      end
      S_L3: begin
        op_cmd <= 4'b1000; op_addr <= 20'hf0003; op_n <= 5'd1; op_wd[0] <= 8'haa; op_go <= 1'b1; st <= S_OP; ret <= S_CAPS;
      end
      S_CAPS: begin
        op_cmd <= 4'b1001; op_addr <= 20'h00000; op_n <= 5'd16; op_go <= 1'b1;
        st <= S_OP; ret <= S_CAPS2;
      end
      S_CAPS2: begin
        if (fault == 8'd9) begin
          // the capabilities are assumed (no read): DP-H3
          caps[0] <= 8'h14; caps[1] <= 8'h1e; caps[2] <= 8'h84; caps[3] <= 8'h80; caps[14] <= 8'h00;
          bw <= (8'h1e < MAXRATE) ? 8'h1e : MAXRATE;
          bwmax <= (8'h1e < MAXRATE) ? 8'h1e : MAXRATE;
          nl <= (4 < LANES) ? 4 : LANES;
          enh <= 1'b1; tps3 <= 1'b0; tps4 <= 1'b1; rdi <= 7'd0;
        end else begin
          bw <= (caps[1] < MAXRATE) ? caps[1] : MAXRATE;
          bwmax <= (caps[1] < MAXRATE) ? caps[1] : MAXRATE;
          nl <= (caps[2][4:0] < LANES) ? caps[2][4:0] : LANES;
          enh <= caps[2][7];
          tps3 <= caps[2][6];
          tps4 <= caps[3][7];
          rdi <= caps[14][6:0];
        end
        if (FEC != 0) begin
          fec_next <= (PR != 0) ? S_PRC0 : (PROBE != 0) ? S_PR0 : (CODING != 0) ? S_G_RATES : S_CFG;
          st <= S_F0;
        end else
        st <= (PROBE != 0) ? S_PR0 : (CODING != 0) ? S_G_RATES : S_CFG;
      end
      // ---- FEC (FEC = 1): FEC_CAPABILITY_0 is read, FEC_READY written before link training starts (DP2 3.5.1.5.5); fault 86 never writes it
      S_F0: begin
        op_cmd <= 4'b1001; op_addr <= 20'h00090; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_F1;
      end
      S_F1: begin
        fcap <= op_rd[0];
        if (op_rd[0][0] && fault != 8'd86) begin
          op_cmd <= 4'b1000; op_addr <= 20'h00120; op_n <= 5'd1; op_wd[0] <= 8'h01; op_go <= 1'b1; st <= S_OP; ret <= fec_next;
        end else st <= fec_next;
      end
      // ---- DPCD probes (PROBE = 1): the accesses of DP2 2.11.1.2 / 2.12.3.2 a conforming DPRX answers in a defined way; with a defective DPRX (+DP_SINKFAULT) the rules
      //      DP-D1 (write to the read-only capability field acknowledged), DP-X8 (NACK of a read of an unsupported address), DP-X5 (reserved reply command) and DP-X7
      //      (read reply longer than requested) are reached by this source traffic
      S_PR0: begin
        op_cmd <= 4'b1000; op_addr <= 20'h00000; op_n <= 5'd1; op_wd[0] <= 8'h14; op_go <= 1'b1; st <= S_OP; ret <= S_PR1;
      end
      S_PR1: begin
        op_cmd <= 4'b1001; op_addr <= 20'h07000; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_PR2;
      end
      S_PR2: begin
        op_cmd <= 4'b1001; op_addr <= 20'h00200; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= (CODING != 0) ? S_G_RATES : S_CFG;
      end
      // ---- the configuration
      S_CFG: begin
        op_cmd <= 4'b1000; op_addr <= 20'h00100; op_n <= 5'd2;
        op_wd[0] <= (fault == 8'd10 && first_cfg) ? 8'h0b : bw;
        op_wd[1] <= {(enh && fault != 8'd7), 2'd0, nl[4:0]};
        op_go <= 1'b1; st <= S_OP; ret <= S_CFG2;
        first_cfg <= 1'b0;
      end
      S_CFG2: begin
        op_cmd <= 4'b1000; op_addr <= 20'h00108; op_n <= 5'd1; op_wd[0] <= 8'h01; op_go <= 1'b1; st <= S_OP; ret <= (nrep != 0) ? S_LINIT : S_CR0;
      end
      // ---- the links of an LTTPR chain: first the link into the repeater nearest the DPTX (repeater n), last the link into the DPRX; fault 103 skips repeater 1's link, 104 does
      //      not read the repeater's capabilities, 105 trains the links in the wrong order (nearest the DPRX first)
      S_LINIT: begin
        hop <= (fault == 8'd105) ? 1 : nrep;
        st <= S_LSETUP;
      end
      S_LSETUP: begin
        if (hop == 0) begin
          a_tps <= 20'h00102; a_lane <= 20'h00103; a_st <= 20'h00202; stat_n <= 5'd6; rdi <= caps[14][6:0];
          st <= S_LGO;
        end else begin
          a_tps <= 20'hf0010 + 80 * (hop - 1); a_lane <= 20'hf0011 + 80 * (hop - 1); a_st <= 20'hf0030 + 80 * (hop - 1); stat_n <= 5'd5;
          st <= (fault == 8'd104) ? S_LGO : S_L4;
        end
      end
      S_L4: begin
        // TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx (128b/132b: the 128b/132b one at +12h)
        op_cmd <= 4'b1001; op_addr <= a_tps + ((CODING != 0) ? 20'h12 : 20'h10); op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_L5;
      end
      S_L5: begin
        rdi <= op_rd[0][6:0];
        op_cmd <= 4'b1001; op_addr <= a_tps + 20'h11; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_LGO;
      end
      S_LGO: begin
        if (CODING == 0) st <= S_CR0;
        else begin
          for (l = 0; l < 4; l = l + 1) pre[4 * l +: 4] <= 4'd0;
          tx_vs <= 16'd0; m_mode <= 4'd7; wcnt <= 0; reads <= 0; st <= S_G_T1;
        end
      end
      S_LNEXT: begin
        if (fault == 8'd105) hop <= (hop == nrep) ? 0 : hop + 1;
        else hop <= (fault == 8'd103 && hop == 2) ? 0 : hop - 1;
        st <= S_LSETUP;
      end
      // ---- clock recovery
      S_CR0: begin
        vs <= (fault == 8'd2) ? 8'h55 : 8'h00;
        pe <= 8'h00;
        tx_vs <= (fault == 8'd2) ? 16'h1111 : 16'h0000;
        tx_pe <= 16'h0000;
        m_mode <= 4'd1;
        reads <= 0; same <= 0; lastadj0 <= 8'hff; lastadj1 <= 8'hff;
        // the TRAINING_PATTERN_SET write follows the change of the transmitted pattern
        wcnt <= 0;
        st <= S_C14;
      end
      S_C14: begin
        // two cycles of the new pattern on the link before the write
        wcnt <= wcnt + 1;
        if (wcnt == 3) begin
          set_lanes;
          op_cmd <= 4'b1000; op_addr <= a_tps;
          op_n <= (fault == 8'd1) ? 5'd1 : 5'd1 + nl[4:0];
          op_wd[0] <= 8'h21;
          for (l = 0; l < 4; l = l + 1) op_wd[1 + l] <= lanebyte[l];
          op_go <= 1'b1; st <= S_OP; ret <= S_CR_WAIT; wcnt <= 0;
        end
      end
      S_CR_WAIT: begin
        wcnt <= wcnt + 1;
        if (wcnt > ((fault == 8'd3) ? 10 : 120) * US) begin
          wcnt <= 0;
          st <= S_CR_RD;
        end
      end
      S_CR_RD: begin
        op_cmd <= 4'b1001; op_addr <= a_st; op_n <= stat_n; op_go <= 1'b1; st <= S_OP; ret <= S_CR_EVAL;
      end
      S_CR_EVAL: begin
        for (l = 0; l < 6; l = l + 1) s202[l] = (hop == 0 || l < 3) ? op_rd[l] : (l == 3) ? 8'd0 : op_rd[l - 1];
        lock = 1'b1;
        nlock = 0;
        for (l = 0; l < 4; l = l + 1) if (l < nl && !s202[l / 2][4 * (l % 2)]) lock = 1'b0;
        if (lock) begin
          st <= S_EQ0;
        end else begin
          reads <= reads + 1;
          adj_same = (reads != 0) && lastadj0 == s202[4] && lastadj1 == s202[5];
          lastadj0 <= s202[4]; lastadj1 <= s202[5];
          same <= adj_same ? same + 1 : 1;
          maxvs = 1'b0;
          for (l = 0; l < 4; l = l + 1) if (l < nl && vs[2 * l +: 2] == 2'd3) maxvs = 1'b1;
          if ((adj_same ? same + 1 : 1) >= 5 || maxvs || reads + 1 >= 10) begin
            st <= S_CR_FAIL;
          end else begin
            for (l = 0; l < 4; l = l + 1) if (l < nl) begin
              a0 = s202[4 + l / 2] >> (4 * (l % 2));
              vs[2 * l +: 2] <= a0[1:0];
              pe[2 * l +: 2] <= a0[3:2];
              if (a0[1:0] + a0[3:2] > 3) vs[2 * l +: 2] <= 2'd3 - a0[3:2];
              tx_vs[4 * l +: 2] <= (a0[1:0] + a0[3:2] > 3) ? 2'd3 - a0[3:2] : a0[1:0];
              tx_pe[4 * l +: 2] <= a0[3:2];
            end
            st <= S_C13;
            wcnt <= 0;
          end
        end
      end
      S_C13: begin
        // lane settings written (after the registers above settled)
        wcnt <= wcnt + 1;
        if (wcnt == 1) begin
          set_lanes;
          op_cmd <= 4'b1000; op_addr <= a_lane; op_n <= nl[4:0];
          for (l = 0; l < 4; l = l + 1) op_wd[l] <= lanebyte[l];
          op_go <= 1'b1; st <= S_OP; ret <= S_CR_WAIT; wcnt <= 0;
        end
      end
      S_CR_FAIL: begin
        // clock recovery failed: clear the pattern and fall back to a lower rate (a repeater link that fails ends the run)
        op_cmd <= 4'b1000; op_addr <= a_tps; op_n <= 5'd1; op_wd[0] <= 8'h00; op_go <= 1'b1; st <= S_OP; ret <= (hop != 0) ? S_FAIL : S_C12;
        m_mode <= 4'd5;
      end
      S_C12: begin
        fb_eq <= 1'b0;
        if (fb_eq) begin
          // equalization failed: fewer lanes at the same rate; only a failure with one lane lowers the rate
          if (nl > 1) begin nl <= nl / 2; st <= S_CFG; end
          else if (next_rate(bw) == 8'h00) st <= S_FAIL;
          else begin bw <= next_rate(bw); st <= S_CFG; end
        end else if (next_rate(bw) == 8'h00) begin
          // clock recovery failed at RBR: fewer lanes, the rate back up
          if (nl > 1) begin nl <= nl / 2; bw <= bwmax; st <= S_CFG; end
          else st <= S_FAIL;
        end else begin bw <= next_rate(bw); st <= S_CFG; end
      end
      // ---- channel equalization
      S_EQ0: begin
        // a repeater link is equalized with TPS4 (DP2 3.6.6.1; fault 106: TPS2)
        pat <= (hop != 0) ? ((fault == 8'd106) ? 8'd2 : 8'd7) : (fault == 8'd8) ? 8'd2 : tps4 ? 8'd7 : tps3 ? 8'd3 : 8'd2;
        m_mode <= (hop != 0) ? ((fault == 8'd106) ? 4'd2 : 4'd4) : (fault == 8'd8) ? 4'd2 : tps4 ? 4'd4 : tps3 ? 4'd3 : 4'd2;
        wcnt <= 0;
        st <= S_C11;
      end
      S_C11: begin
        wcnt <= wcnt + 1;
        if (wcnt == 3) begin
          set_lanes;
          op_cmd <= 4'b1000; op_addr <= a_tps; op_n <= 5'd1 + nl[4:0];
          // SCRAMBLING_DISABLE set for TPS1..3, clear for TPS4
          op_wd[0] <= (pat == 8'd7) ? ((fault == 8'd5) ? (8'd7 | 8'h20) : 8'd7) : ((fault == 8'd5) ? pat : (pat | 8'h20));
          for (l = 0; l < 4; l = l + 1) op_wd[1 + l] <= lanebyte[l];
          op_go <= 1'b1; st <= S_OP; ret <= S_EQ_WAIT; wcnt <= 0; reads <= 0;
        end
      end
      S_EQ_WAIT: begin
        wcnt <= wcnt + 1;
        wlen = (fault == 8'd4 || (fault == 8'd107 && hop != 0)) ? 10 : (rdi == 0) ? 500 : rdi * 4000 + 100;
        if (wcnt > wlen * US) begin wcnt <= 0; st <= S_EQ_RD; end
      end
      S_EQ_RD: begin
        op_cmd <= 4'b1001; op_addr <= a_st; op_n <= stat_n; op_go <= 1'b1; st <= S_OP; ret <= S_EQ_EVAL;
      end
      S_EQ_EVAL: begin
        for (l = 0; l < 6; l = l + 1) s202[l] = (hop == 0 || l < 3) ? op_rd[l] : (l == 3) ? 8'd0 : op_rd[l - 1];
        eqok = s202[2][0];
        for (l = 0; l < 4; l = l + 1) if (l < nl && s202[l / 2][4 * (l % 2) +: 3] != 3'd7) eqok = 1'b0;
        if (eqok) begin
          m_mode <= 4'd5;
          if (FEC != 0 && fault == 8'd87) fec_req <= 1'b1;      // FEC_DECODE_EN while the training pattern is still selected (DP-F8)
          if (fault == 8'd6) st <= S_EQ_DONE; else begin
            op_cmd <= 4'b1000; op_addr <= a_tps; op_n <= 5'd1; op_wd[0] <= 8'h00; op_go <= 1'b1; st <= S_OP; ret <= (hop != 0) ? S_LNEXT : S_EQ_DONE;
          end
        end else if (reads + 1 >= 6) begin
          reads <= 0;
          fb_eq <= 1'b1;
          st <= S_CR_FAIL;
        end else begin
          reads <= reads + 1;
          for (l = 0; l < 4; l = l + 1) if (l < nl) begin
            a0 = s202[4 + l / 2] >> (4 * (l % 2));
            vs[2 * l +: 2] <= a0[1:0]; pe[2 * l +: 2] <= a0[3:2];
            tx_vs[4 * l +: 2] <= a0[1:0]; tx_pe[4 * l +: 2] <= a0[3:2];
          end
          wcnt <= 0;
          st <= S_C10;
        end
      end
      S_C10: begin
        wcnt <= wcnt + 1;
        if (wcnt == 1) begin
          set_lanes;
          op_cmd <= 4'b1000; op_addr <= a_lane; op_n <= nl[4:0];
          for (l = 0; l < 4; l = l + 1) op_wd[l] <= lanebyte[l];
          op_go <= 1'b1; st <= S_OP; ret <= S_EQ_WAIT; wcnt <= 0;
        end
      end
      S_EQ_DONE: begin
        m_mode <= 4'd5;
        wcnt <= wcnt + 1;
        if (FEC != 0 && fault == 8'd85 && wcnt == 50) fec_req <= 1'b1;   // FEC_DECODE_EN fewer than 1000 LL codes after the training (DP-F6)
        if (wcnt > 20 * US) begin
          m_mode <= (MST != 0) ? 4'd10 : 4'd6;
          st <= (MST != 0) ? S_M0 : S_VIDEO;
          wcnt <= 0;
          mi <= 0;
        end
      end
      // ---- MST (DP2 2.6, 2.14): the MTP stream runs (m_mode 10); MSTM_CTRL, the two ALLOCATE_PAYLOAD sideband messages with their replies, the VC payload ID table, the ACT
      S_M0: begin
        op_cmd <= 4'b1000; op_addr <= 20'h00111; op_n <= 5'd1; op_wd[0] <= 8'h07; op_go <= 1'b1; st <= S_OP; ret <= (SBM != 0) ? S_SB0 : S_M1; sbi <= 0;
      end
      // ---- the sideband program: write packets to DOWN_REQ / UP_REP, read replies / up requests (header driven: the packet length and EMT come from the header), clear the ready bit
      S_SB0: begin
        if (sbi >= sb_nops(sbvar(0))) st <= S_M1;
        else begin
          sbw = sb_op(sbvar(0), sbi);
          sbt <= sbw[25:24]; sbl <= sbw[23:16]; sbo <= sbw[15:0]; sbk <= 0;
          case (sbw[25:24])
            2'd0: begin sbbase <= 20'h01000; st <= S_SBW; end
            2'd1: begin sbbase <= 20'h01400; sbbit <= 8'h10; st <= S_SBR0; end
            2'd2: begin sbbase <= 20'h01600; sbbit <= 8'h20; st <= S_SBR0; end
            default: begin sbbase <= 20'h01200; st <= S_SBW; end
          endcase
        end
      end
      S_SBW: begin
        sbn <= (sbl - sbk > 16) ? 16 : sbl - sbk;
        op_cmd <= 4'b1000;
        op_addr <= sbbase + sbk + ((fault == 8'd195 && sbi == 0 && sbk == 0) ? 16 : 0);
        op_n <= ((sbl - sbk > 16) ? 16 : sbl - sbk);
        for (l = 0; l < 16; l = l + 1) op_wd[l] <= sb_byte(sbo + sbk + l);
        op_go <= 1'b1; st <= S_OP; ret <= S_SBW2;
      end
      S_SBW2: begin
        sbk <= sbk + sbn;
        if (sbk + sbn >= sbl) begin sbi <= sbi + 1; st <= S_SB0; end else st <= S_SBW;
      end
      S_SBR0: begin
        op_cmd <= 4'b1001; op_addr <= 20'h02003; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_SBR1; wcnt <= 0;
      end
      S_SBR1: begin
        if ((op_rd[0] & sbbit) != 8'd0) st <= S_SBR2; else st <= S_SBR1W;
      end
      S_SBR1W: begin
        wcnt <= wcnt + 1;
        if (wcnt > 100 * US) st <= S_SBR0;
      end
      S_SBR2: begin
        op_cmd <= 4'b1001; op_addr <= sbbase; op_n <= 5'd16; op_go <= 1'b1; st <= S_OP; ret <= S_SBR3;
      end
      S_SBR3: begin
        // the header: hl = 1 + LCT / 2 + 2 bytes, the body length in the byte before the last, EMT in the last one (DP2 Table 2-213)
        sblct = op_rd[0][7:4];
        sbhl = 3 + sblct / 2;
        sbbl = op_rd[sbhl - 2] & 8'h3f;
        sbpl <= sbhl + sbbl;
        sbemt <= op_rd[sbhl - 1][6];
        sbk <= 16;
        if (sbhl + sbbl > 16) st <= S_SBR4; else st <= S_SBR5;
      end
      S_SBR4: begin
        sbn <= (sbpl - sbk > 16) ? 16 : sbpl - sbk;
        op_cmd <= 4'b1001; op_addr <= sbbase + sbk; op_n <= ((sbpl - sbk > 16) ? 16 : sbpl - sbk); op_go <= 1'b1; st <= S_OP; ret <= S_SBR4W;
      end
      S_SBR4W: begin
        sbk <= sbk + sbn;
        if (sbk + sbn >= sbpl) st <= S_SBR5; else st <= S_SBR4;
      end
      S_SBR5: begin
        if (fault == 8'd196 && sbt == 2 && sbi == sb_nops(sbvar(0)) - 2) st <= S_SBR6;       // the ready bit of the last up request is not cleared (DP-B12)
        else begin op_cmd <= 4'b1000; op_addr <= 20'h02003; op_n <= 5'd1; op_wd[0] <= sbbit; op_go <= 1'b1; st <= S_OP; ret <= S_SBR6; end
      end
      S_SBR6: begin
        if (sbemt) begin sbi <= sbi + 1; st <= S_SB0; end else st <= S_SBR0;
      end
      S_M1: begin
        op_cmd <= 4'b1000; op_addr <= 20'h01000; op_n <= (mi == 2) ? 5'd6 : 5'd9;
        for (l = 0; l < 9; l = l + 1) op_wd[l] <= mpack(mi) >> (8 * (8 - l));
        // the message for a device behind the branch is not answered by the branch: the next step does not wait for a reply
        op_go <= 1'b1; st <= S_OP; ret <= (mi == 2) ? S_M7 : S_M2;
      end
      S_M2: begin
        op_cmd <= 4'b1001; op_addr <= 20'h02003; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_M3; wcnt <= 0;
      end
      S_M3: begin
        if (op_rd[0][4]) st <= S_M4; else st <= S_M3W;
      end
      S_M3W: begin
        wcnt <= wcnt + 1;
        if (wcnt > 100 * US) st <= S_M2;
      end
      S_M4: begin
        op_cmd <= 4'b1001; op_addr <= 20'h01400; op_n <= 5'd9; op_go <= 1'b1; st <= S_OP; ret <= S_M5;
      end
      S_M5: begin
        op_cmd <= 4'b1000; op_addr <= 20'h02003; op_n <= 5'd1; op_wd[0] <= 8'h10; op_go <= 1'b1; st <= S_OP; ret <= S_M6;
      end
      S_M6: begin
        if (mi == 0) begin mi <= 1; st <= S_M1; end else if (mi == 1 && MSTB != 0) begin mi <= 2; st <= S_M1; end else st <= S_M7;
      end
      S_M7: begin
        op_cmd <= 4'b1000; op_addr <= 20'h001c0; op_n <= 5'd3; op_wd[0] <= 8'd1; op_wd[1] <= (M128 != 0) ? 8'd0 : ST1; op_wd[2] <= (M128 != 0) ? c1t(0) : C1; op_go <= 1'b1; st <= S_OP; ret <= S_M8;
      end
      S_M8: begin
        op_cmd <= 4'b1000; op_addr <= 20'h001c0; op_n <= 5'd3; op_wd[0] <= 8'd2; op_wd[1] <= (M128 != 0) ? c1g(0) : ST2; op_wd[2] <= (M128 != 0) ? C2G : C2; op_go <= 1'b1; st <= S_OP; ret <= S_M9;
      end
      S_M9: begin
        op_cmd <= 4'b1001; op_addr <= 20'h002c0; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_M10; wcnt <= 0;
      end
      S_M10: begin
        if (op_rd[0][0]) st <= S_M11; else st <= S_M10W;
      end
      S_M10W: begin
        wcnt <= wcnt + 1;
        if (wcnt > 100 * US) st <= S_M9;
      end
      S_M11: begin
        // table updated: clear the bit, stage the allocation in the time slot generator and request the ACT
        op_cmd <= 4'b1000; op_addr <= 20'h002c0; op_n <= 5'd1; op_wd[0] <= 8'h01; op_go <= 1'b1; st <= S_OP; ret <= S_M12;
        for (l = 1; l < 64; l = l + 1) stag[l] <= (l >= ST1 && l < ST1 + C1) ? 8'd1 : (l >= ST2 && l < ST2 + C2) ? 8'd2 : 8'd0;
      end
      S_M12: begin
        if (M128 != 0) begin act_arm <= 1'b1; m_mode <= 4'd11; end                // the next LLCP carries ACT and the video starts
        else act_req <= 1'b1;
        st <= S_M13;
      end
      S_M13: begin
        op_cmd <= 4'b1001; op_addr <= 20'h002c0; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_M14; wcnt <= 0;
      end
      S_M14: begin
        if (op_rd[0][1]) st <= S_M15; else st <= S_M14W;
      end
      S_M14W: begin
        wcnt <= wcnt + 1;
        if (wcnt > 100 * US) st <= S_M13;
      end
      S_M15: begin
        op_cmd <= 4'b1000; op_addr <= 20'h002c0; op_n <= 5'd1; op_wd[0] <= 8'h02; op_go <= 1'b1; st <= S_OP; ret <= S_M16;
      end
      S_M16: begin
        // the streams run until the sink has verified them
      end
      S_VIDEO: begin
        if (CODING != 0 && VIDEO != 0) m_mode <= 4'd11;
        // Panel Replay: the late enable of fault 151, the start of the VSC schedule of the generator once FEC runs (fault 140: FEC never does), the status read near its end
        if (PR != 0) begin
          prcnt <= prcnt + 1;
          if (fault == 8'd151 && !pr_late && prcnt > 50 * US) begin
            pr_late <= 1'b1;
            op_cmd <= 4'b1000; op_addr <= 20'h001b0; op_n <= 5'd1; op_wd[0] <= 8'h41; op_go <= 1'b1; st <= S_OP; ret <= S_VIDEO;
          end else if (!pr_go && prcnt > 150 * US && (fault == 8'd140 || fec_started) && (fault != 8'd151 || pr_late)) pr_go <= 1'b1;
          else if (pr_go && !pr_rd && pr_run && prf >= 2) begin
            pr_rd <= 1'b1;
            op_cmd <= 4'b1001; op_addr <= 20'h02020; op_n <= 5'd3; op_go <= 1'b1; st <= S_OP; ret <= S_VIDEO;
          end
        end
        if (PWR != 0 && !pw_done) begin
          pwcnt <= pwcnt + 1;
          if (pwcnt > 300 * US) begin pwcnt <= 0; pw_done <= 1'b1; st <= (PWRGRANT != 0) ? S_W0 : S_W2; end
        end
        // FEC: the DPCD side of the run. Phase 0: the idle / video stream runs for 100 us, FEC_DECODE_EN is asked for; 1: 5.2 ms later FEC_STATUS is read (the running indicator
        // must be set within 5 ms of the sequence); 2: the error counter select is written and FEC_ERROR_COUNT read (fault 88 reads only 00282h); 3: done
        if (FEC != 0 && !(irq_pend && hpd && hpd_cnt > 10 * US)) begin
          fcnt <= fcnt + 1;
          case (fphase)
            0: if (fcnt > 100 * US) begin fec_req <= (fault != 8'd140); fphase <= 1; fcnt <= 0; end
            1: if (fcnt > 5200 * US && fec_started) begin
                 op_cmd <= 4'b1001; op_addr <= 20'h00280; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_VIDEO; fphase <= 2;
               end
            2: begin
                 op_cmd <= 4'b1000; op_addr <= 20'h00120; op_n <= 5'd1; op_wd[0] <= 8'h03; op_go <= 1'b1; st <= S_OP; ret <= S_VIDEO; fphase <= 3;
               end
            3: begin
                 op_cmd <= 4'b1001; op_addr <= (fault == 8'd88) ? 20'h00282 : 20'h00281; op_n <= (fault == 8'd88) ? 5'd1 : 5'd2; op_go <= 1'b1; st <= S_OP; ret <= S_VIDEO; fphase <= 4;
               end
            default: ;
          endcase
        end
        // an IRQ_HPD: read the link / sink status (DP2 2.12.4.4) once HPD is back
        if (irq_pend && hpd && hpd_cnt > ((fault == 8'd162) ? 101000 : 10) * US) begin
          irq_pend <= 1'b0;
          op_cmd <= 4'b1001; op_addr <= 20'h00200; op_n <= 5'd6; op_go <= 1'b1; st <= S_OP; ret <= S_IRQ_RD;
        end
      end
      // link maintenance (CTS-LL 4.3.2): a lost lock in the status read after the IRQ_HPD is answered with a new link training (fault 160: ignored, 161: trained although every lock is set)
      S_IRQ_RD: begin
        irq_lost = 1'b0;
        for (l = 0; l < 4; l = l + 1) if (l < nl && op_rd[2 + l / 2][4 * (l % 2) +: 3] != 3'd7) irq_lost = 1'b1;
        if (!op_rd[4][0]) irq_lost = 1'b1;
        if ((irq_lost && fault != 8'd160) || (!irq_lost && fault == 8'd161)) begin first_cfg <= 1'b1; st <= S_CFG; end
        else st <= S_VIDEO;
      end
      // ---- 128b/132b link training (DP2 3.5.2.16): the coding is selected first, then rate and lane count; 128b/132b_TPS1 / TPS2, TX FFE presets in TRAINING_LANEx_SET
      S_G_RATES: begin
        op_cmd <= 4'b1001; op_addr <= 20'h02215; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_G_SEL;
      end
      S_G_SEL: begin
        g_rates <= op_rd[0];
        gbw <= g_pick(MAXRATE, op_rd[0]);
        first_cfg <= 1'b1;
        cr_seen <= 1'b0;
        st <= (g_pick(MAXRATE, op_rd[0]) == 8'd0) ? S_FAIL : S_G_CFGA;
      end
      S_G_CFGA: begin
        // normal: MAIN_LINK_CHANNEL_CODING_SET first; fault 51 writes the rate and lane count first (DP-G8)
        if (fault == 8'd51) begin
          op_cmd <= 4'b1000; op_addr <= 20'h00100; op_n <= 5'd2; op_wd[0] <= gbw; op_wd[1] <= {1'b1, 2'd0, nl[4:0]};
        end else begin
          op_cmd <= 4'b1000; op_addr <= 20'h00108; op_n <= 5'd1; op_wd[0] <= 8'h02;
        end
        op_go <= 1'b1; st <= S_OP; ret <= S_G_CFGB;
      end
      S_G_CFGB: begin
        if (fault == 8'd51) begin
          op_cmd <= 4'b1000; op_addr <= 20'h00108; op_n <= 5'd1; op_wd[0] <= 8'h02;
        end else begin
          op_cmd <= 4'b1000; op_addr <= 20'h00100; op_n <= 5'd2; op_wd[0] <= gbw; op_wd[1] <= {1'b1, 2'd0, nl[4:0]};
        end
        op_go <= 1'b1; st <= S_OP; ret <= (nrep != 0) ? S_LINIT : S_G_T1;
        for (l = 0; l < 4; l = l + 1) pre[4 * l +: 4] <= 4'd0;
        tx_vs <= 16'd0;
        m_mode <= 4'd7;
        wcnt <= 0;
        reads <= 0;
      end
      S_G_T1: begin
        wcnt <= wcnt + 1;
        if (wcnt == 3) begin
          op_cmd <= 4'b1000; op_addr <= a_tps; op_n <= 5'd1 + nl[4:0];
          op_wd[0] <= 8'h01;
          for (l = 0; l < 4; l = l + 1) op_wd[1 + l] <= {4'd0, pre[4 * l +: 4]};
          op_go <= 1'b1; st <= S_OP; ret <= S_G_CRW; wcnt <= 0;
        end
      end
      S_G_CRW: begin
        wcnt <= wcnt + 1;
        if (wcnt > 150 * US) begin wcnt <= 0; st <= S_G_CRR; end
      end
      S_G_CRR: begin
        op_cmd <= 4'b1001; op_addr <= a_st; op_n <= stat_n; op_go <= 1'b1; st <= S_OP; ret <= S_G_CRE;
      end
      S_G_CRE: begin
        for (l = 0; l < 6; l = l + 1) s202[l] = (hop == 0 || l < 3) ? op_rd[l] : (l == 3) ? 8'd0 : op_rd[l - 1];
        lock = 1'b1;
        for (l = 0; l < 4; l = l + 1) if (l < nl && !s202[l / 2][4 * (l % 2)]) lock = 1'b0;
        if (lock) begin
          cr_seen <= 1'b1;
          m_mode <= 4'd8;
          wcnt <= 0;
          reads <= 0;
          st <= S_G_T2;
        end else if (reads + 1 >= 10) begin
          cr_seen <= 1'b0;
          st <= S_G_FAIL;
        end else begin
          reads <= reads + 1;
          for (l = 0; l < 4; l = l + 1) if (l < nl) begin
            pre[4 * l +: 4] <= s202[4 + l / 2] >> (4 * (l % 2));
            tx_vs[4 * l +: 4] <= s202[4 + l / 2] >> (4 * (l % 2));
          end
          wcnt <= 0;
          st <= S_G_W103;
          gret <= S_G_CRW;
        end
      end
      S_G_W103: begin
        wcnt <= wcnt + 1;
        if (wcnt == 1) begin
          op_cmd <= 4'b1000; op_addr <= a_lane; op_n <= nl[4:0];
          for (l = 0; l < 4; l = l + 1) op_wd[l] <= {4'd0, pre[4 * l +: 4]};
          op_go <= 1'b1; st <= S_OP; ret <= gret; wcnt <= 0;
        end
      end
      S_G_T2: begin
        wcnt <= wcnt + 1;
        if (wcnt == 3) begin
          op_cmd <= 4'b1000; op_addr <= a_tps; op_n <= 5'd1 + nl[4:0];
          op_wd[0] <= 8'h02;
          for (l = 0; l < 4; l = l + 1) op_wd[1 + l] <= {4'd0, pre[4 * l +: 4]};
          op_go <= 1'b1; st <= S_OP; ret <= S_G_EQW; wcnt <= 0;
        end
      end
      S_G_EQW: begin
        wcnt <= wcnt + 1;
        wlen = (hop != 0) ? ((fault == 8'd107) ? 10 : (rdi == 0) ? 500 : rdi * 4000 + 100) : 500;
        if (wcnt > wlen * US) begin wcnt <= 0; st <= S_G_EQR; end
      end
      S_G_EQR: begin
        op_cmd <= 4'b1001; op_addr <= a_st; op_n <= stat_n; op_go <= 1'b1; st <= S_OP; ret <= S_G_EQE;
      end
      S_G_EQE: begin
        for (l = 0; l < 6; l = l + 1) s202[l] = (hop == 0 || l < 3) ? op_rd[l] : (l == 3) ? 8'd0 : op_rd[l - 1];
        eqok = s202[2][0];
        for (l = 0; l < 4; l = l + 1) if (l < nl && s202[l / 2][4 * (l % 2) +: 3] != 3'd7) eqok = 1'b0;
        if (eqok) begin
          m_mode <= 4'd9;
          wcnt <= 0;
          st <= S_G_DONE;
        end else if (reads + 1 >= 6) begin
          st <= S_G_FAIL;
        end else begin
          reads <= reads + 1;
          for (l = 0; l < 4; l = l + 1) if (l < nl) begin
            pre[4 * l +: 4] <= s202[4 + l / 2] >> (4 * (l % 2));
            tx_vs[4 * l +: 4] <= s202[4 + l / 2] >> (4 * (l % 2));
          end
          wcnt <= 0;
          st <= S_G_W103;
          gret <= S_G_EQW;
        end
      end
      S_G_DONE: begin
        // the idle stream runs for 100 us, then TRAINING_PATTERN_SET is cleared
        wcnt <= wcnt + 1;
        if (wcnt > ((hop != 0) ? 5 : 100) * US) begin
          op_cmd <= 4'b1000; op_addr <= a_tps; op_n <= 5'd1; op_wd[0] <= 8'h00; op_go <= 1'b1; st <= S_OP; ret <= (hop != 0) ? S_LNEXT : (MST != 0) ? S_M0 : S_VIDEO;
        end
      end
      S_G_FAIL: begin
        op_cmd <= 4'b1000; op_addr <= a_tps; op_n <= 5'd1; op_wd[0] <= 8'h00; op_go <= 1'b1; st <= S_OP; ret <= (hop != 0) ? S_FAIL : S_G_NEXT;
        if (m_mode == 4'd8) m_mode <= 4'd9;
      end
      S_G_NEXT: begin
        if (nl > 1 && cr_seen) begin
          nl <= nl / 2;
          st <= S_G_CFGA;
        end else begin
          gbw <= g_next(gbw, g_rates);
          cr_seen <= 1'b0;
          st <= (g_next(gbw, g_rates) == 8'd0) ? S_FAIL : S_G_CFGA;
        end
      end
      S_FAIL: begin
        failed <= 1'b1;
      end
      // ---- Panel Replay (PR = 1; DP2 2.17.4, Figure 2-153): the capability read (fault 149: not), the configuration with the enable bit clear (150: not written, bit 0 is set together with it), then the enable
      //      write before the link training (151: after it, in S_VIDEO)
      S_PRC0: begin
        if (fault == 8'd149) st <= S_PRC1;
        else begin op_cmd <= 4'b1001; op_addr <= 20'h000b0; op_n <= 5'd5; op_go <= 1'b1; st <= S_OP; ret <= S_PRC1; end
      end
      S_PRC1: begin
        if (fault == 8'd150) st <= S_PRC2;
        else begin op_cmd <= 4'b1000; op_addr <= 20'h001b0; op_n <= 5'd1; op_wd[0] <= 8'h40; op_go <= 1'b1; st <= S_OP; ret <= S_PRC2; end
      end
      S_PRC2: begin
        if (fault == 8'd151) st <= S_CFG;
        else begin op_cmd <= 4'b1000; op_addr <= 20'h001b0; op_n <= 5'd1; op_wd[0] <= 8'h41; op_go <= 1'b1; st <= S_OP; ret <= S_CFG; end
      end
      // ---- power states (PWR != 0; DP2 5.1.5, 5.2.5, 5.2.5.1.1, 3.6.10): the wake timeout requests are read and granted (PWRGRANT), SET_POWER_STATE D3 (02h / 05h, fault 130: 03h) and the main link
      //      off, 2 ms later the wake write (01h) retried until it is answered (fault 131: it is given up after the first missing reply and another transaction follows inside the wake timeout),
      //      then a new link training (fault 134: none, the stream goes on)
      S_W0: begin
        if (fault == 8'd133) st <= S_W1;                          // the request is not read
        else begin op_cmd <= 4'b1001; op_addr <= 20'h02211; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_W1; end
      end
      S_W1: begin
        if (fault == 8'd133 || op_rd[0] != 8'd0) begin
          op_cmd <= 4'b1000; op_addr <= 20'h00119; op_n <= 5'd1; op_wd[0] <= 8'h01; op_go <= 1'b1; st <= S_OP; ret <= (nrep != 0) ? S_W1B : S_W2;
        end else st <= (nrep != 0) ? S_W1B : S_W2;
      end
      S_W1B: begin
        op_cmd <= 4'b1001; op_addr <= 20'hf0005; op_n <= 5'd1; op_go <= 1'b1; st <= S_OP; ret <= S_W1C;
      end
      S_W1C: begin
        if (op_rd[0][6:0] != 7'd0) begin
          op_cmd <= 4'b1000; op_addr <= 20'hf0005; op_n <= 5'd1; op_wd[0] <= 8'h80; op_go <= 1'b1; st <= S_OP; ret <= S_W2;
        end else st <= S_W2;
      end
      S_W2: begin
        op_cmd <= 4'b1000; op_addr <= 20'h00600; op_n <= 5'd1; op_wd[0] <= (fault == 8'd130) ? 8'h03 : (PWR == 2) ? 8'h05 : 8'h02; op_go <= 1'b1; st <= S_OP; ret <= S_W3;
        pwcnt <= 0;
      end
      S_W3: begin
        if (fault != 8'd134) m_mode <= 4'd0;                      // fault 134: the transmitter keeps sending the stream through the sleep and the wake
        pwcnt <= pwcnt + 1;
        if (pwcnt > 2000 * US) begin pwcnt <= 0; st <= S_W4; end
      end
      S_W4: begin
        op_wake <= 1'b1; op_giveup <= (fault == 8'd131) && !pw_try;
        op_cmd <= 4'b1000; op_addr <= 20'h00600; op_n <= 5'd1; op_wd[0] <= 8'h01; op_go <= 1'b1; st <= S_OP; ret <= S_W5;
      end
      S_W5: begin
        op_wake <= 1'b0; op_giveup <= 1'b0;
        if (!op_ack) begin
          pw_try <= 1'b1;
          op_cmd <= 4'b1001; op_addr <= 20'h00000; op_n <= 5'd16; op_go <= 1'b1; st <= S_OP; ret <= S_W6;
          pwcnt <= 0;
        end else st <= S_W7;
      end
      S_W6: begin
        pwcnt <= pwcnt + 1;
        if (pwcnt > 3300 * US) begin pwcnt <= 0; st <= S_W4; end
      end
      S_W7: begin
        if (fault == 8'd134) st <= S_VIDEO;
        else if (CODING != 0) begin first_cfg <= 1'b1; cr_seen <= 1'b0; st <= S_G_CFGA; end   // 128b/132b: the coding is selected again, then rate and lane count (DP2 3.5.2.16)
        else begin first_cfg <= 1'b1; st <= S_CFG; end
      end
      S_OP: begin
        if (op_done) begin
          if (ret == S_CAPS2) begin
            for (l = 0; l < 16; l = l + 1) caps[l] <= op_rd[l];
          end
          st <= ret;
        end
      end
      default: if (CODING == 0) st <= S_RST;
    endcase
  end

  // ---- 8b/10b encoder of DP2 3.1.7 (the tables of crates/dp/src/c8b10b.rs, ANSI INCITS 230 Annex A): {running disparity after, code group} of symbol (d, k) at running disparity rd
  // (0 = RD-, 1 = RD+); bit 9 of the group is `a` (sent first). An undefined K symbol encodes to the group 0.
  function [10:0] enc8(input [7:0] d, input k, input rd);
    reg [5:0] s6;
    reg [3:0] s4;
    reg       rd1, a7, rdn;
    reg [9:0] kc, g;
    integer   x, y, n6, n4, i;
    begin
      x = d[4:0];
      y = d[7:5];
      s6 = 6'd0; s4 = 4'd0; rd1 = rd; a7 = 1'b0; kc = 10'd0; g = 10'd0; rdn = rd;
      if (k) begin
        case ({y[2:0], x[4:0]})
          {3'd0, 5'd28}: kc = rd ? 10'b1100001011 : 10'b0011110100;
          {3'd1, 5'd28}: kc = rd ? 10'b1100000110 : 10'b0011111001;
          {3'd2, 5'd28}: kc = rd ? 10'b1100001010 : 10'b0011110101;
          {3'd3, 5'd28}: kc = rd ? 10'b1100001100 : 10'b0011110011;
          {3'd4, 5'd28}: kc = rd ? 10'b1100001101 : 10'b0011110010;
          {3'd5, 5'd28}: kc = rd ? 10'b1100000101 : 10'b0011111010;
          {3'd6, 5'd28}: kc = rd ? 10'b1100001001 : 10'b0011110110;
          {3'd7, 5'd28}: kc = rd ? 10'b1100000111 : 10'b0011111000;
          {3'd7, 5'd23}: kc = rd ? 10'b0001010111 : 10'b1110101000;
          {3'd7, 5'd27}: kc = rd ? 10'b0010010111 : 10'b1101101000;
          {3'd7, 5'd29}: kc = rd ? 10'b0100010111 : 10'b1011101000;
          {3'd7, 5'd30}: kc = rd ? 10'b1000010111 : 10'b0111101000;
          default: kc = 10'd0;
        endcase
        g = kc;
        n6 = 0;
        for (i = 0; i < 10; i = i + 1) n6 = n6 + kc[i];
        rdn = (n6 == 5) ? rd : ~rd;
      end else begin
        case (x)
          0: s6 = rd ? 6'b011000 : 6'b100111;
          1: s6 = rd ? 6'b100010 : 6'b011101;
          2: s6 = rd ? 6'b010010 : 6'b101101;
          3: s6 = rd ? 6'b110001 : 6'b110001;
          4: s6 = rd ? 6'b001010 : 6'b110101;
          5: s6 = rd ? 6'b101001 : 6'b101001;
          6: s6 = rd ? 6'b011001 : 6'b011001;
          7: s6 = rd ? 6'b000111 : 6'b111000;
          8: s6 = rd ? 6'b000110 : 6'b111001;
          9: s6 = rd ? 6'b100101 : 6'b100101;
          10: s6 = rd ? 6'b010101 : 6'b010101;
          11: s6 = rd ? 6'b110100 : 6'b110100;
          12: s6 = rd ? 6'b001101 : 6'b001101;
          13: s6 = rd ? 6'b101100 : 6'b101100;
          14: s6 = rd ? 6'b011100 : 6'b011100;
          15: s6 = rd ? 6'b101000 : 6'b010111;
          16: s6 = rd ? 6'b100100 : 6'b011011;
          17: s6 = rd ? 6'b100011 : 6'b100011;
          18: s6 = rd ? 6'b010011 : 6'b010011;
          19: s6 = rd ? 6'b110010 : 6'b110010;
          20: s6 = rd ? 6'b001011 : 6'b001011;
          21: s6 = rd ? 6'b101010 : 6'b101010;
          22: s6 = rd ? 6'b011010 : 6'b011010;
          23: s6 = rd ? 6'b000101 : 6'b111010;
          24: s6 = rd ? 6'b001100 : 6'b110011;
          25: s6 = rd ? 6'b100110 : 6'b100110;
          26: s6 = rd ? 6'b010110 : 6'b010110;
          27: s6 = rd ? 6'b001001 : 6'b110110;
          28: s6 = rd ? 6'b001110 : 6'b001110;
          29: s6 = rd ? 6'b010001 : 6'b101110;
          30: s6 = rd ? 6'b100001 : 6'b011110;
          31: s6 = rd ? 6'b010100 : 6'b101011;
          default: s6 = 6'd0;
        endcase
        n6 = 0;
        for (i = 0; i < 6; i = i + 1) n6 = n6 + s6[i];
        rd1 = (n6 == 3) ? rd : ~rd;
        a7 = (y == 7) && ((!rd1 && (x == 17 || x == 18 || x == 20)) || (rd1 && (x == 11 || x == 13 || x == 14)));
        case (y)
          0: s4 = rd1 ? 4'b0100 : 4'b1011;
          1: s4 = rd1 ? 4'b1001 : 4'b1001;
          2: s4 = rd1 ? 4'b0101 : 4'b0101;
          3: s4 = rd1 ? 4'b0011 : 4'b1100;
          4: s4 = rd1 ? 4'b0010 : 4'b1101;
          5: s4 = rd1 ? 4'b1010 : 4'b1010;
          6: s4 = rd1 ? 4'b0110 : 4'b0110;
          7: s4 = a7 ? (rd1 ? 4'b1000 : 4'b0111) : (rd1 ? 4'b0001 : 4'b1110);
          default: s4 = 4'd0;
        endcase
        n4 = 0;
        for (i = 0; i < 4; i = i + 1) n4 = n4 + s4[i];
        rdn = (n4 == 2) ? rd1 : ~rd1;
        g = {s6, s4};
      end
      enc8 = {rdn, g};
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------
  // FEC (FEC = 1, 8b/10b, DP2 3.5.1.5, crates/dp/src/fec.rs): between the scrambler and the lane skew the logical symbols are 8b/10b encoded (running disparity per lane); after the
  // enable request FEC_DECODE_EN is sent in the place of the six (twelve) FEC_PARITY_PH symbols and the FEC_PM, then every 250 (500) LL codes per lane the parity codes of two interleaved
  // RS(254,250) encoders (Tables 3-14 / 3-15 split, CD_ADJ of Tables 3-16 / 3-17), an FEC_PM after every 256th (128th) block; after FECBLKS blocks FEC_DECODE_DIS replaces the parity of
  // the last block. While FEC control codes are sent the link layer stalls (the generator does not advance).
  // ---------------------------------------------------------------------------------------------------------------------------------
  localparam integer FLL  = (LANES == 1) ? 500 : 250;     // LL codes per lane in an interleaved FEC block
  localparam integer FNP  = (LANES == 1) ? 12 : 6;        // parity codes + CD_ADJ per lane after the LL codes
  localparam integer FPER = (LANES == 1) ? 128 : 256;     // blocks between two FEC_PM
  localparam integer FSEQ = (LANES == 1) ? 13 : 7;        // symbols of FEC_DECODE_EN / FEC_DECODE_DIS
  localparam [2:0] FS_OFF = 0, FS_EN = 1, FS_LL = 2, FS_PAR = 3, FS_PM = 4, FS_DIS = 5;
  reg  [2:0]  fec_st;
  integer     fec_pos, fec_blk, fec_tot;
  reg         fec_req, fec_started, fec_hold, fec_done, f80, f81, f82;   // fec_req: the main FSM asks for FEC_DECODE_EN
  reg  [3:0]  rdq, rd_ll;                                  // running disparity per lane (1 = RD+)
  reg  [9:0]  rsr [0:15];                                  // RS encoder registers r0..r3 of the encoders E0, O0, E1, O1 (pair 0 = lanes 0 / 1, pair 1 = lanes 2 / 3)
  reg  [39:0] fpe [0:1];                                   // final parity symbols P0..P3 (10 bits each) of the E and O encoder of each pair
  reg  [39:0] fpo [0:1];
  reg  [9:0]  fcode [0:3];
  reg  [9:0]  cdly [0:3][0:7];
  reg  [7:0]  fcd [0:3];
  reg         fck [0:3];
  reg  [10:0] fenc;
  integer     fq, fa, fr;
  reg  [7:0]  fby;
  reg  [3:0]  fex;
  reg  [9:0]  fs0, fs1;

  // GF(2^10), primitive polynomial x^10 + x^3 + 1
  function [9:0] gm10(input [9:0] a, input [9:0] b);
    reg [9:0] x, r;
    integer n;
    begin
      x = a; r = 10'd0;
      for (n = 0; n < 10; n = n + 1) begin
        if (b[n]) r = r ^ x;
        x = {x[8:0], 1'b0} ^ (x[9] ? 10'h009 : 10'h000);
      end
      gm10 = r;
    end
  endfunction

  function [9:0] rev10(input [9:0] g);
    integer n;
    begin
      for (n = 0; n < 10; n = n + 1) rev10[n] = g[9 - n];
    end
  endfunction

  // one RS(254,250) encoder step: G(x) = x^4 + 15 x^3 + 54 x^2 + 120 x + 64
  task automatic rs_step(input integer e, input [9:0] s);
    reg [9:0] fb;
    begin
      fb = s ^ rsr[4 * e + 3];
      rsr[4 * e + 3] = rsr[4 * e + 2] ^ gm10(10'd15, fb);
      rsr[4 * e + 2] = rsr[4 * e + 1] ^ gm10(10'd54, fb);
      rsr[4 * e + 1] = rsr[4 * e + 0] ^ gm10(10'd120, fb);
      rsr[4 * e + 0] = gm10(10'd64, fb);
    end
  endtask

  // the FEC_DECODE_EN / FEC_DECODE_DIS sequence symbol idx (DP2 Table 3-18; K28.1 3Ch, K30.7 FEh, K23.7 F7h); faults 83 / 84 change the fifth symbol
  function [7:0] fseq_d(input en, input integer idx);
    reg [7:0] a, b;
    begin
      a = en ? 8'hfe : 8'hf7;
      b = en ? 8'hf7 : 8'hfe;
      if (LANES == 1) begin
        case (idx)
          0, 6, 9, 12: fseq_d = 8'h3c;
          1, 2, 3, 7, 8: fseq_d = a;
          default: fseq_d = b;
        endcase
      end else begin
        case (idx)
          0, 6: fseq_d = 8'h3c;
          1, 2, 3: fseq_d = a;
          default: fseq_d = b;
        endcase
      end
      if (idx == 4 && ((en && fault == 8'd83) || (!en && fault == 8'd84))) fseq_d = a;
    end
  endfunction

  // the CD_ADJ symbol (Tables 3-16, 3-17) for the extra four bits, the disparity after the last LL code and the one after the last parity code
  function [7:0] cdadj_d(input [3:0] extra, input same);
    reg [1:0] hg, dc;
    reg [7:0] x, xx, y;
    begin
      hg = extra[3:2]; dc = extra[1:0];
      x = (dc == 2'd0) ? 8'd3 : (dc == 2'd1) ? 8'd5 : (dc == 2'd2) ? 8'd10 : 8'd12;
      if (same) begin
        xx = x;
        y = (hg == 2'd0) ? 8'd1 : (hg == 2'd1) ? 8'd2 : (hg == 2'd2) ? 8'd5 : 8'd6;
      end else begin
        case (hg)
          2'd0: begin xx = x; y = 8'd0; end
          2'd1: begin xx = (dc == 2'd0) ? 8'd2 : (dc == 2'd1) ? 8'd4 : (dc == 2'd2) ? 8'd8 : 8'd15; y = 8'd3; end
          2'd2: begin xx = x; y = 8'd4; end
          default: begin xx = x; y = 8'd7; end
        endcase
      end
      cdadj_d = (y << 5) | xx;
    end
  endfunction

  function [7:0] fec_pb_l0(input integer idx, input [39:0] pe, input [39:0] po);
    begin
      case (idx)
        0: fec_pb_l0 = (8'd0 | pe[39:32]);
        1: fec_pb_l0 = (8'd0 | po[29:23]);
        2: fec_pb_l0 = ((8'd0 | pe[19:15]) << 3) | (8'd0 | po[22:20]);
        3: fec_pb_l0 = ((8'd0 | pe[14:10]) << 3);
        4: fec_pb_l0 = (8'd0 | po[7:0]);
        5: fec_pb_l0 = ((8'd0 | po[9:8]) << 2) | (8'd0 | pe[31:30]);
        default: fec_pb_l0 = 8'd0;
      endcase
    end
  endfunction
  function [7:0] fec_pb_l1(input integer idx, input [39:0] pe, input [39:0] po);
    begin
      case (idx)
        0: fec_pb_l1 = (8'd0 | po[39:32]);
        1: fec_pb_l1 = (8'd0 | pe[29:23]);
        2: fec_pb_l1 = ((8'd0 | po[19:15]) << 3) | (8'd0 | pe[22:20]);
        3: fec_pb_l1 = ((8'd0 | po[14:10]) << 3);
        4: fec_pb_l1 = (8'd0 | pe[7:0]);
        5: fec_pb_l1 = ((8'd0 | pe[9:8]) << 2) | (8'd0 | po[31:30]);
        default: fec_pb_l1 = 8'd0;
      endcase
    end
  endfunction
  function [7:0] fec_pb_1l(input integer idx, input [39:0] pe, input [39:0] po);
    begin
      case (idx)
        0: fec_pb_1l = (8'd0 | pe[39:32]);
        1: fec_pb_1l = ((8'd0 | po[39:35]) << 3) | ((8'd0 | pe[31:30]) << 1);
        2: fec_pb_1l = ((8'd0 | po[34:30]) << 3);
        3: fec_pb_1l = (8'd0 | pe[29:22]);
        4: fec_pb_1l = ((8'd0 | po[29:25]) << 3) | ((8'd0 | pe[21:20]) << 1);
        5: fec_pb_1l = ((8'd0 | po[24:20]) << 3);
        6: fec_pb_1l = (8'd0 | pe[19:12]);
        7: fec_pb_1l = (8'd0 | po[19:13]);
        8: fec_pb_1l = ((8'd0 | pe[9:5]) << 3) | (8'd0 | po[12:10]);
        9: fec_pb_1l = ((8'd0 | pe[4:0]) << 3);
        10: fec_pb_1l = (8'd0 | po[7:0]);
        11: fec_pb_1l = ((8'd0 | po[9:8]) << 2) | (8'd0 | pe[11:10]);
        default: fec_pb_1l = 8'd0;
      endcase
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------
  // The 8b/10b main link at the logical-symbol level (crates/dp/src/ml.rs SstEnc)
  // ---------------------------------------------------------------------------------------------------------------------------------
  localparam integer HW = HWP, VH = VHP, VT = VTOT, HBLANK = (SDP != 0 && HBLK < 56) ? 56 : HBLK;
  localparam integer VSTART = (VT - VH >= 2) ? 2 : 1;
  // valid symbols per transfer unit: fault 170 sends the stream without any stuffing (the link layer fully subscribed)
  function integer vv(input integer x);
    vv = (fault == 8'd170) ? 32 : VALIDP;
  endfunction
  localparam integer SDPR = 1 + 2 * (4 / LANES) + 5 * (8 / LANES) + 1;     // rows of an SDP (14 / 26 / 50 on 4 / 2 / 1 lane)
  localparam integer NPX = (HW + LANES - 1) / LANES;
  localparam integer NDATA = NPX * 3;
  localparam integer REPV = 4 / LANES;
  function integer apl(input integer x);
    apl = 1 + NDATA + ((NDATA - 1) / vv(0)) * (32 - vv(0));
  endfunction
  function integer sq(input integer x);
    sq = enhf ? 4 : 1;                // symbols of a BS / SR sequence
  endfunction
  function integer tvb(input integer x);
    tvb = apl(0) + sq(0);
  endfunction
  function integer tmsa(input integer x);
    tmsa = apl(0) + sq(0) + 3 * REPV;
  endfunction
  function integer lpn(input integer x);
    lpn = apl(0) + sq(0) + 3 * REPV + HBLANK;
  endfunction
  localparam integer MSA_LEN = (LANES == 4) ? 12 : (LANES == 2) ? 21 : 40;
  localparam [7:0] K_BE = 8'hfb, K_FS = 8'hfe, K_FE = 8'hf7, K_BS = 8'hbc, K_SR = 8'h1c, K_BF = 8'h7c, K_SS = 8'h5c, K_SE = 8'hfd, K_RES = 8'h9c;

  reg  [3:0]  g_mode;
  integer     ti, lc, y, bsn, ic, vbn;
  integer     fld;                              // interlaced video: the field of line y (0 top, 1 bottom)
  // MST time slot generator (g_mode 10, crates/dp/src/mst.rs MstEnc): one time slot per cycle on lane 0
  integer     msl, mpos, mtpn, act_left, mk_i;
  integer     ecf_run, ecf_k, mframes, vidx1, vidx2, vn, vy, vr, vb;
  reg         ecf_act_next, f112, f113, f114;
  reg  [63:0] ECFW;
  reg         sr_sent, act_want, slot0_now, act_ok;
  reg  [7:0]  actv [0:63];
  integer     kcnt [0:3];
  reg  [8:0]  msym;
  reg  [7:0]  mdat;

  // the symbol of stream `id` after n symbols (crates/dp/src/mstvid.rs): {K flag, byte}; 600 symbols per frame
  function [8:0] mv_sym(input integer id, input integer n);
    integer pos, y, r, x, c, line;
    reg [7:0] px;
    begin
      pos = n % 600;
      if (pos < 594) begin
        y = pos / 99; r = pos % 99;
        if (r == 0) mv_sym = {1'b1, kcode(1)};
        else if (r <= 96) begin
          x = (r - 1) / 3; c = (r - 1) % 3;
          px = pixel(x + 8 * (id - 1), y, c);
          if (fault == 8'd113 && id == 1 && pos == 1) px = px ^ 8'h40;
          mv_sym = {1'b0, px};
        end else if (r == 97) mv_sym = {1'b1, kcode(0)};
        else mv_sym = {1'b0, (y + 1 >= 6) ? 8'd1 : 8'd0};
      end else begin
        line = 6 + (pos - 594) / 2;
        if ((pos - 594) % 2 == 0) mv_sym = {1'b1, kcode(0)};
        else mv_sym = {1'b0, (fault == 8'd114 && id == 1 && line == 8) ? 8'd3 : 8'd1};
      end
    end
  endfunction

  function [7:0] ecf_b(input integer k);
    begin
      ecf_b = ECFW[8 * (k % 8) +: 8];
      if (fault == 8'd110 && k == 20) ecf_b = ecf_b ^ 8'h10;
    end
  endfunction

  function keepout(input integer p);
    keepout = (p == 0) || (p >= 1 && p <= 34) || (p >= 988 && p <= 1019);
  endfunction

  function [7:0] kcode(input integer x);
    case (x)
      0: kcode = 8'hf7; 1: kcode = 8'hfb; 2: kcode = 8'h1c; 3: kcode = 8'h5c; 4: kcode = 8'h7c; 5: kcode = 8'hdc; 6: kcode = 8'hfd; default: kcode = 8'hfe;
    endcase
  endfunction
  reg         vbid_done;
  reg  [15:0] lfsr [0:3];
  reg  [2:0]  hist [0:3];                       // is-SR flags of the last three symbols per lane
  reg  [8:0]  dly [0:3][0:7];                   // skew delay lines (two symbols per lane)
  reg  [8:0]  sym [0:3];                        // the logical symbol of this cycle per lane (bit 8 = K)
  reg  [8:0]  outs [0:3];
  reg         fdone;
  integer     frames;
  integer     q, r2, di, px, cc, xx, rowi, per;
  reg  [7:0]  pv;
  reg         scr_on;
  reg  [15:0] lf;
  reg  [7:0]  mk;
  reg         srsym;
  reg  [7:0]  vbb;
  reg  [7:0]  data;

  function [15:0] scr_next(input [15:0] b);
    reg [15:0] o;
    begin
      o[0] = b[8]; o[1] = b[9]; o[2] = b[10]; o[3] = b[11] ^ b[8]; o[4] = b[12] ^ b[9] ^ b[8]; o[5] = b[13] ^ b[10] ^ b[9] ^ b[8];
      o[6] = b[14] ^ b[11] ^ b[10] ^ b[9]; o[7] = b[15] ^ b[12] ^ b[11] ^ b[10]; o[8] = b[0] ^ b[13] ^ b[12] ^ b[11]; o[9] = b[1] ^ b[14] ^ b[13] ^ b[12];
      o[10] = b[2] ^ b[15] ^ b[14] ^ b[13]; o[11] = b[3] ^ b[15] ^ b[14]; o[12] = b[4] ^ b[15]; o[13] = b[5]; o[14] = b[6]; o[15] = b[7];
      scr_next = o;
    end
  endfunction

  function [7:0] scr_mask(input [15:0] b);
    integer n;
    begin
      for (n = 0; n < 8; n = n + 1) scr_mask[n] = b[15 - n];
    end
  endfunction

  // the pixel (x, y) component c of the test pattern (crates/dp/src/ml.rs pixel)
  function [7:0] pixel(input integer x, input integer yy, input integer c);
    integer t;
    begin
      if (c == 0) pixel = (x * 16 + yy) & 255;
      else if (c == 1) pixel = (yy * 32 + x) & 255;
      else begin t = (x / 2 + yy); pixel = (t % 2 == 0) ? 8'hc3 : 8'h3c; end
    end
  endfunction

  // MSA packet of Figure 2-18 for the default video (Video::default()): symbol (bit 8 = K) of lane `ln` at row `rw`
  function [8:0] msa_sym(input integer ln, input integer rw);
    reg [7:0] m2, m1, m0, n2, n1, n0, ht0, ht1, hs0, hs1, hw0, hw1, vt0, vt1, vs0, vs1, vh0, vh1, hsp, vsp, hswl, vswl, mi0, mi1;
    reg [8:0] ss, se;
    reg [8:0] g [0:5];
    integer gi;
    begin
      m2 = 8'h01; m1 = 8'h23; m0 = 8'h45; n2 = 8'h08; n1 = 8'h00; n0 = 8'h00;
      ht0 = ((HW + 16) >> 8) & 255; ht1 = (HW + 16) & 255; hs0 = 8'h00; hs1 = 8'h06; hw0 = (HW >> 8) & 255; hw1 = HW & 255; vt0 = (VTOT >> 8) & 255; vt1 = VTOT & 255; vs0 = 8'h00; vs1 = VSTART; vh0 = (VH >> 8) & 255; vh1 = VH & 255;
      hsp = 8'h80; vsp = 8'h80; hswl = 8'h02; vswl = 8'h01; mi0 = 8'h21; mi1 = ((ILACE == 2) ? 8'h01 : 8'h00) | ((fault == 8'd183) ? 8'h02 : 8'h00);
      ss = {1'b1, K_SS}; se = {1'b1, K_SE};
      msa_sym = 9'd0;
      if (LANES == 4) begin
        case (rw)
          0, 1: msa_sym = ss;
          2: msa_sym = {1'b0, m2};
          3: msa_sym = {1'b0, m1};
          4: msa_sym = {1'b0, m0};
          5: msa_sym = (ln == 0) ? {1'b0, ht0} : (ln == 1) ? {1'b0, hs0} : (ln == 2) ? {1'b0, hw0} : {1'b0, n2};
          6: msa_sym = (ln == 0) ? {1'b0, ht1} : (ln == 1) ? {1'b0, hs1} : (ln == 2) ? {1'b0, hw1} : {1'b0, n1};
          7: msa_sym = (ln == 0) ? {1'b0, vt0} : (ln == 1) ? {1'b0, vs0} : (ln == 2) ? {1'b0, vh0} : {1'b0, n0};
          8: msa_sym = (ln == 0) ? {1'b0, vt1} : (ln == 1) ? {1'b0, vs1} : (ln == 2) ? {1'b0, vh1} : {1'b0, mi0};
          9: msa_sym = (ln == 0) ? {1'b0, hsp} : (ln == 1) ? {1'b0, vsp} : (ln == 2) ? 9'd0 : {1'b0, mi1};
          10: msa_sym = (ln == 0) ? {1'b0, hswl} : (ln == 1) ? {1'b0, vswl} : 9'd0;
          11: msa_sym = se;
          default: msa_sym = 9'd0;
        endcase
      end else if (LANES == 2) begin
        case (rw)
          0, 1: msa_sym = ss;
          2, 11: msa_sym = {1'b0, m2};
          3, 12: msa_sym = {1'b0, m1};
          4, 13: msa_sym = {1'b0, m0};
          5: msa_sym = (ln == 0) ? {1'b0, ht0} : {1'b0, hs0};
          6: msa_sym = (ln == 0) ? {1'b0, ht1} : {1'b0, hs1};
          7: msa_sym = (ln == 0) ? {1'b0, vt0} : {1'b0, vs0};
          8: msa_sym = (ln == 0) ? {1'b0, vt1} : {1'b0, vs1};
          9: msa_sym = (ln == 0) ? {1'b0, hsp} : {1'b0, vsp};
          10: msa_sym = (ln == 0) ? {1'b0, hswl} : {1'b0, vswl};
          14: msa_sym = (ln == 0) ? {1'b0, hw0} : {1'b0, n2};
          15: msa_sym = (ln == 0) ? {1'b0, hw1} : {1'b0, n1};
          16: msa_sym = (ln == 0) ? {1'b0, vh0} : {1'b0, n0};
          17: msa_sym = (ln == 0) ? {1'b0, vh1} : {1'b0, mi0};
          18: msa_sym = (ln == 0) ? 9'd0 : {1'b0, mi1};
          19: msa_sym = 9'd0;
          20: msa_sym = se;
          default: msa_sym = 9'd0;
        endcase
      end else begin
        // one lane: SS SS, three groups of (m2 m1 m0, six bytes), m2 m1 m0 n2 n1 n0 mi0 mi1 z SE
        if (rw < 2) msa_sym = ss;
        else if (rw < 2 + 27) begin
          gi = (rw - 2) / 9;
          cc = (rw - 2) % 9;
          if (cc == 0) msa_sym = {1'b0, m2};
          else if (cc == 1) msa_sym = {1'b0, m1};
          else if (cc == 2) msa_sym = {1'b0, m0};
          else begin
            if (gi == 0) begin g[0] = {1'b0, ht0}; g[1] = {1'b0, ht1}; g[2] = {1'b0, vt0}; g[3] = {1'b0, vt1}; g[4] = {1'b0, hsp}; g[5] = {1'b0, hswl}; end
            else if (gi == 1) begin g[0] = {1'b0, hs0}; g[1] = {1'b0, hs1}; g[2] = {1'b0, vs0}; g[3] = {1'b0, vs1}; g[4] = {1'b0, vsp}; g[5] = {1'b0, vswl}; end
            else begin g[0] = {1'b0, hw0}; g[1] = {1'b0, hw1}; g[2] = {1'b0, vh0}; g[3] = {1'b0, vh1}; g[4] = 9'd0; g[5] = 9'd0; end
            msa_sym = g[cc - 3];
          end
        end else begin
          case (rw - 29)
            0: msa_sym = {1'b0, m2};
            1: msa_sym = {1'b0, m1};
            2: msa_sym = {1'b0, m0};
            3: msa_sym = {1'b0, n2};
            4: msa_sym = {1'b0, n1};
            5: msa_sym = {1'b0, n0};
            6: msa_sym = {1'b0, mi0};
            7: msa_sym = {1'b0, mi1};
            8: msa_sym = 9'd0;
            9: msa_sym = se;
            default: msa_sym = 9'd0;
          endcase
        end
      end
    end
  endfunction

  // ---- secondary data packet (SDP = 1, four lanes): an Audio INFOFRAME SDP v1.2 in the vertical blanking line after the MSA line, crates/dp/src/sdps.rs e2e_sdp
  // RS(15,13) over GF(16) (DP2 2.2.6.1, crates/dp/src/sdp.rs): G(x) = x^2 + 3 x + 2, nibbles low nibble of the first byte first; the parity byte is r0 << 4 | r1
  function [3:0] gmul4(input [3:0] a, input [3:0] b);
    reg [3:0] x, y, r;
    integer n;
    begin
      x = a; y = b; r = 4'd0;
      for (n = 0; n < 4; n = n + 1) begin
        if (y[0]) r = r ^ x;
        x = {x[2:0], 1'b0} ^ (x[3] ? 4'b0011 : 4'b0000);
        y = {1'b0, y[3:1]};
      end
      gmul4 = r;
    end
  endfunction

  function [7:0] pbyte(input [31:0] w, input integer nb);
    reg [3:0] r1, r0, fb, nib;
    integer n;
    begin
      r1 = 4'd0; r0 = 4'd0;
      for (n = 0; n < 2 * nb; n = n + 1) begin
        nib = w[4 * n +: 4];
        fb = nib ^ r1;
        r1 = r0 ^ gmul4(fb, 4'd3);
        r0 = gmul4(fb, 4'd2);
      end
      pbyte = {r0, r1};
    end
  endfunction

  function [7:0] sdp_pl(input integer i);
    sdp_pl = (i == 0) ? 8'h11 : (i == 1) ? 8'h0d : 8'd0;   // the Audio InfoFrame body of crates/dp/src/sdps.rs e2e_sdp: CT 1 CC 1, SF 3 SS 1
  endfunction

  // the header byte `i` of the SDP of kind 0 (Audio INFOFRAME SDP v1.2, HB = 00h 84h 1Bh 48h) or kind 1 (Audio_TimeStamp, 00h 01h 17h 48h); fault 116 changes the packet ID of
  // the INFOFRAME SDP (DP-Q3), 118 its HB2 (DP-Q1)
  function [7:0] sdp_hb(input integer kind, input integer i);
    begin
      case (i)
        0: sdp_hb = (kind == 0 && fault == 8'd116) ? 8'h01 : 8'h00;
        1: sdp_hb = (kind == 2) ? 8'h07 : (kind == 0) ? 8'h84 : (kind == 3) ? 8'h02 : (kind == 4) ? 8'h82 : 8'h01;
        2: sdp_hb = (kind == 2) ? 8'h06 : (kind == 0) ? ((fault == 8'd118) ? 8'h1a : 8'h1b) : (kind == 3) ? 8'h00 : (kind == 4) ? 8'h1d : 8'h17;
        default: sdp_hb = (kind == 2) ? 8'h10 : (kind == 3) ? ((fault == 8'd205 && y == VH - 1) ? 8'h31 : 8'h01) : (kind == 4) ? 8'h4c : 8'h48;
      endcase
    end
  endfunction

  // payload byte `i` of the Audio_Stream SDP number asn (stereo, IEC 60958-like, crates/dp/src/audio.rs frame / sample): sample s = i / 8, channel c = (i % 8) / 4, byte b = i % 4
  integer     asn;                              // SDP = 3: the number of the Audio_Stream SDP being sent (frame x active lines + line)
  function [7:0] as_byte(input integer i);
    integer k, c, b, cb, par, n;
    reg [23:0] smp;
    reg [7:0] b3;
    begin
      k = 4 * asn + i / 8; c = (i % 8) / 4; b = i % 4;
      smp = (k * 32'h010203 + c * 32'h0f0f0f + 32'h123456) & 32'hffffff;
      cb = ((k + c) % 7 == 0) ? 1 : 0;
      par = cb;
      for (n = 0; n < 24; n = n + 1) par = par ^ smp[n];
      b3 = {1'b1, 1'b0, (c == 1) ? 2'd2 : (k % 192 == 0) ? 2'd0 : 2'd1, par[0], cb[0], 1'b0, 1'b0};
      if (fault == 8'd200 && asn == 5 && i == 15) b3[3] = ~b3[3];                              // the parity bit of one sub-frame (DP-Q8)
      if (fault == 8'd201 && asn == 5 && i == 15) b3[6] = 1'b1;                                // the reserved bit (DP-Q6)
      if (fault == 8'd202 && asn == 48 && i == 3) b3[5:4] = 2'd1;                              // the preamble of channel 1 at the start of the first audio block (frame 192): 01b (DP-Q7)
      as_byte = (b == 0) ? smp[7:0] : (b == 1) ? smp[15:8] : (b == 2) ? smp[23:16] : b3;
    end
  endfunction

  // payload byte `i` (32 bytes on the wire): kind 0 the bytes 7 i + 3, kind 1 Maud (512) and Naud (f_LS / 48 kHz = bw / 2 x 1125) as 24-bit big endian values followed by 00h (fault 119: Maud x 2)
  function [7:0] sdp_pb(input integer kind, input integer i);
    integer maud, naud;
    begin
      maud = (fault == 8'd119) ? 1024 : 512;
      naud = (bw / 2) * 1125;
      if (kind == 0) sdp_pb = sdp_pl(i);
      else if (kind == 3) sdp_pb = as_byte(i);
      else if (kind == 4) sdp_pb = (i == 0) ? ((fault == 8'd204) ? 8'hb0 : 8'h30) : (i == 3) ? 8'h10 : (i == 20 && fault == 8'd203) ? 8'h55 : 8'd0;   // AVI InfoFrame: Y 01b, A0, VIC 16 (crates/dp/src/audio.rs Avi)
      else if (kind == 2) begin
        // the VSC SDP for Panel Replay (Table 2-234): DB1, the CRCs (DB2 .. DB7, only with CRC_VALID), the region
        case (i)
          1: sdp_pb = prb1;
          2: sdp_pb = prb1[2] ? 8'h34 : 8'h00;
          3: sdp_pb = prb1[2] ? 8'h12 : 8'h00;
          4: sdp_pb = prb1[2] ? 8'h78 : 8'h00;
          5: sdp_pb = prb1[2] ? 8'h56 : 8'h00;
          6: sdp_pb = prb1[2] ? 8'hbc : 8'h00;
          7: sdp_pb = prb1[2] ? 8'h9a : 8'h00;
          8: sdp_pb = prx[7:0];
          9: sdp_pb = prx[15:8];
          10: sdp_pb = prw[7:0];
          11: sdp_pb = prw[15:8];
          12: sdp_pb = pry[7:0];
          13: sdp_pb = pry[15:8];
          14: sdp_pb = prh[7:0];
          15: sdp_pb = prh[15:8];
          default: sdp_pb = 8'd0;
        endcase
      end else case (i)
        0: sdp_pb = maud >> 16;
        1: sdp_pb = maud >> 8;
        2: sdp_pb = maud;
        4: sdp_pb = naud >> 16;
        5: sdp_pb = naud >> 8;
        6: sdp_pb = naud;
        default: sdp_pb = 8'd0;
      endcase
    end
  endfunction

  // row `rw` of an SDP on lane `ln` (SS, the header bytes 4 / LANES rows, their parity, groups of four data rows and a parity row with lane l carrying the bytes 4 LANES g + 4 l .. + 3, SE);
  // crates/dp/src/rx.rs decode_sdp. Faults 28 / 29 break a header / payload parity byte (DP-S1 / DP-S2)
  function [8:0] sdp_raw(input integer kind, input integer ln, input integer rw);
    integer nh, ngrp, base, g, r;
    reg [31:0] w;
    begin
      nh = 4 / LANES;
      ngrp = 8 / LANES;
      base = 1 + 2 * nh;
      sdp_raw = 9'd0;
      if (rw == 0) sdp_raw = {1'b1, K_SS};
      else if (rw <= nh) sdp_raw = {1'b0, sdp_hb(kind, LANES * (rw - 1) + ln)};
      else if (rw <= 2 * nh) sdp_raw = {1'b0, pbyte({24'd0, sdp_hb(kind, LANES * (rw - 1 - nh) + ln)}, 1) ^ ((fault == 8'd28 && ln == 0 && rw == nh + 1) ? 8'h01 : 8'h00)};
      else if (rw < base + 5 * ngrp) begin
        g = (rw - base) / 5;
        r = (rw - base) % 5;
        if (r < 4) sdp_raw = {1'b0, sdp_pb(kind, 4 * LANES * g + 4 * ln + r)};
        else begin
          w = {sdp_pb(kind, 4 * LANES * g + 4 * ln + 3), sdp_pb(kind, 4 * LANES * g + 4 * ln + 2), sdp_pb(kind, 4 * LANES * g + 4 * ln + 1), sdp_pb(kind, 4 * LANES * g + 4 * ln)};
          sdp_raw = {1'b0, pbyte(w, 4) ^ ((fault == 8'd29 && g == 0 && ln == ((LANES > 1) ? 1 : 0)) ? 8'h10 : 8'h00)};
        end
      end else if (rw == base + 5 * ngrp) sdp_raw = {1'b1, K_SE};
    end
  endfunction

  // the SDP row as sent: the nibble interleave of DP2 Figures 2-48 .. 2-51 on the code-word rows (crates/dp/src/sdp.rs interleave). 4 / 2 lanes: the high nibbles of lanes 0 / 1 and 2 / 3 are
  // exchanged; 1 lane: two consecutive code-words a, b of n symbols leave as n symbols {b low, a low} then n symbols {a high, b high} (header n = 2: HB0 HB1 with their parities; payload n = 5)
  function [8:0] sdp_sym(input integer kind, input integer ln, input integer rw);
    integer u, q, m, k, ra, rb;
    reg [8:0] a, b;
    begin
      sdp_sym = sdp_raw(kind, ln, rw);
      if (LANES > 1) begin
        if (!sdp_sym[8] && rw != 0) begin
          a = sdp_raw(kind, ln & 2, rw);
          b = sdp_raw(kind, ln | 1, rw);
          if (ln % 2 == 0) sdp_sym = {1'b0, b[7:4], a[3:0]};
          else sdp_sym = {1'b0, a[7:4], b[3:0]};
        end
      end else if (rw >= 1 && rw <= 8) begin
        q = (rw - 1) / 4;
        m = (rw - 1) % 4;
        ra = (m % 2 == 0) ? 1 + 2 * q : 5 + 2 * q;
        a = sdp_raw(kind, 0, ra);
        b = sdp_raw(kind, 0, ra + 1);
        if (m < 2) sdp_sym = {1'b0, b[3:0], a[3:0]};
        else sdp_sym = {1'b0, a[7:4], b[7:4]};
      end else if (rw >= 9 && rw < 49) begin
        u = rw - 9;
        q = u / 10;
        m = u % 10;
        k = m % 5;
        a = sdp_raw(kind, 0, 9 + 10 * q + k);
        b = sdp_raw(kind, 0, 9 + 10 * q + 5 + k);
        if (m < 5) sdp_sym = {1'b0, b[3:0], a[3:0]};
        else sdp_sym = {1'b0, a[7:4], b[7:4]};
      end
    end
  endfunction

  // one BS sequence symbol (position 0..3), `sr` selects SR
  function [8:0] bs_sym(input integer pos, input sr);
    begin
      bs_sym = (pos == 0 || pos == 3) ? {1'b1, sr ? K_SR : K_BS} : {1'b1, K_BF};
    end
  endfunction

  initial begin
    pr_run = 0; pr_send = 0; pr_off = 0; prf = 0; prb1 = 0; prx = 0; prw = 0; pry = 0; prh = 0;
    g_mode = 0; ti = 0; lc = 0; y = VH; fld = (ILACE != 0) ? 1 : 0; bsn = 0; ic = 0; frames = 0; fdone = 0; ml_d = 0; ml_k = 0; vbid_done = 0;
    for (q = 0; q < 4; q = q + 1) begin
      lfsr[q] = 16'hffff; hist[q] = 3'd0;
      for (r2 = 0; r2 < 8; r2 = r2 + 1) dly[q][r2] = 9'd0;
    end
  end

  always @(posedge lclk) begin
    // ---- mode changes (crates/dp/src/ml.rs set_mode / apply_mode)
    if (CODING == 0 && m_mode != g_mode) begin
      if (m_mode == 4'd6 && g_mode == 4'd5 && ic != 0) begin
        // video waits for the end of the idle period (no overlap of BS sequences)
      end else begin
        if (g_mode == 4'd0 || (g_mode >= 4'd1 && g_mode <= 4'd4) || (m_mode >= 4'd1 && m_mode <= 4'd4)) bsn = 0;
        g_mode = m_mode;
        ti = 0; lc = 0; ic = 0; y = VH; fdone = 0; fld = (ILACE != 0) ? 1 : 0;
        if (m_mode == 4'd10) begin
          msl = 0; mpos = 0; mtpn = 0; sr_sent = 0; act_left = 0; act_want = 0;
          for (q = 0; q < 64; q = q + 1) actv[q] = 8'd0;
        end
      end
    end
    if (CODING == 0) begin
      // FEC: while the FEC control codes (EN / DIS sequence, parity, FEC_PM) go out the link layer stalls: the generator does not advance
      fec_hold = (FEC != 0) && fec_st != FS_OFF && fec_st != FS_LL;
      if (!fec_hold) begin
      // ---- the logical symbol of each lane for this cycle
      for (q = 0; q < 4; q = q + 1) sym[q] = 9'd0;
      case (g_mode)
        4'd1: for (q = 0; q < 4; q = q + 1) sym[q] = 9'h04a;
        4'd2: begin
          for (q = 0; q < 4; q = q + 1)
            sym[q] = (ti == 0 || ti == 2) ? {1'b1, K_BS} : (ti == 1 || ti == 3) ? 9'h0cb : 9'h04a;
          ti = (ti + 1) % 10;
        end
        4'd3: begin
          for (q = 0; q < 4; q = q + 1)
            sym[q] = (ti < 4) ? {1'b1, K_BS} : (ti < 12) ? 9'h04a : (ti < 14) ? {1'b1, K_BS} : 9'h07e;
          ti = (ti + 1) % 30;
        end
        4'd4: begin
          for (q = 0; q < 4; q = q + 1)
            sym[q] = (ti == 0 || ti == 3) ? {1'b1, K_SR} : (ti == 1 || ti == 2) ? {1'b1, K_BS} : 9'd0;
          ti = (ti + 1) % 252;
        end
        4'd5: begin
          // Idle Pattern: BS sequence, VB-ID, Mvid, Maud, zeros up to the period
          for (q = 0; q < 4; q = q + 1) sym[q] = 9'd0;
          if (ic < sq(0)) begin
            if (ic == 0) bsn = bsn + 1;
            if (ic == 0 && $test$plusargs("DP_DBGIDLE")) $display("IDLE BS %0d at %0t", bsn, $time);
            for (q = 0; q < 4; q = q + 1) sym[q] = bs_sym(ic, ((fault == 8'd18) ? (bsn > 1 && ((bsn - 1) % 512) == 0) : (fault == 8'd25) ? (((bsn - 1) % 10) == 0) : (((bsn - 1) % 512) == 0)));
          end else if (ic < sq(0) + 3 * REPV) begin
            vbb = 8'h09;
            for (q = 0; q < 4; q = q + 1) sym[q] = ((ic - sq(0)) % 3 == 0) ? {1'b0, vbb} : 9'd0;
          end
          ic = ic + 1;
          if (ic >= ((fault == 8'd23) ? 4096 : IDLE_LEN)) ic = 0;
        end
        4'd6: begin
          // ---- video line y at cycle lc
          // Panel Replay: the VSC SDP of this line (the schedule of the file header: entry, CRC, no update, selective update, CRC, exit; frame prf)
          if (PR != 0 && lc == 0) begin
            pr_send = 0; pr_off = 0; prb1 = 8'h00; prx = 0; prw = 0; pry = 0; prh = 0;
            if (pr_run) begin
              case (prf)
                0: begin
                  if (y == ((fault == 8'd142) ? 2 : (fault == 8'd143) ? VT - 3 : VH + 1)) begin
                    pr_send = 1; prb1 = 8'h09;
                    if (fault == 8'd144) begin prx = 16; prw = 8; pry = 1; prh = 2; end else begin prw = HW; prh = VH; end
                  end
                  if (fault == 8'd146 && y == VH + 2) begin pr_send = 1; prb1 = 8'h05; end
                end
                1: if (y == VH + 1) begin pr_send = 1; prb1 = 8'h05 | ((fault == 8'd148) ? 8'h10 : 8'h00); end
                2: if (y == VH + 1) begin pr_send = 1; prb1 = 8'h01; end
                3: if (y == VH + 1 && fault != 8'd145) begin pr_send = 1; prb1 = 8'h09; prx = 16; prw = (fault == 8'd147) ? 6 : 8; pry = 1; prh = 2; end
                4: begin
                  if (y == 0 && fault == 8'd145) begin pr_send = 1; pr_off = 2; prb1 = 8'h09; prx = 16; prw = 8; pry = 1; prh = 2; end
                  if (y == VH + 1) begin pr_send = 1; prb1 = 8'h05; end
                end
                5: if (y == VH + 1) begin pr_send = 1; prb1 = 8'h00; end
                default: ;
              endcase
            end
          end
          if (lc == 0) asn = ((frames > 0) ? frames - 1 : 0) * VH + y;   // the first video frame starts after the blanking lines that began the run
          if (lc == apl(0)) bsn = bsn + 1;
          for (q = 0; q < 4; q = q + 1) begin
            sym[q] = 9'd0;
            if (lc < apl(0)) begin
              if (y < VH) begin
                if (lc == 0) sym[q] = {1'b1, K_BE};
                else begin
                  cc = lc - 1;
                  if (cc % 32 < vv(0)) begin
                    di = (cc / 32) * vv(0) + (cc % 32);
                    px = di / 3;
                    xx = px * LANES + q;
                    sym[q] = (xx < HW) ? {1'b0, pixel(xx, (ILACE != 0) ? 2 * y + fld : y, di % 3)} : 9'd0;
                  end else if (cc % 32 == vv(0) && vv(0) < 31) sym[q] = {1'b1, K_FS};   // 31: one stuffing symbol, FE alone (DP2 2.2.1.4)
                  else if (cc % 32 == 31) sym[q] = {1'b1, K_FE};
                  else sym[q] = 9'd0;
                end
              end else begin
                sym[q] = 9'd0;
                if (fault == 8'd21 && y == VH + 1 && lc == 0) sym[q] = {1'b1, K_BE};
                if (fault == 8'd19 && y == VH + 1 && lc == 2) sym[q] = 9'h05a;
                if (fault == 8'd26 && y == VH + 1 && lc == 1) sym[q] = {1'b1, K_RES};
              end
              if (fault == 8'd27 && y == 1 && lc == 0 && q == 1) sym[q] = 9'h011;
            end else if (lc < tvb(0)) begin
              sym[q] = bs_sym(lc - apl(0), ((fault == 8'd18) ? (bsn > 1 && ((bsn - 1) % 512) == 0) : (fault == 8'd25) ? (((bsn - 1) % 10) == 0) : (((bsn - 1) % 512) == 0)));
              if (lc - apl(0) == 2 && fault == 8'd16 && !fdone && y == VH + 1) sym[q] = {1'b1, K_BS};
            end else if (lc < tmsa(0)) begin
              cc = (lc - tvb(0)) % 3;
              vbb = (y + 1 >= VH) ? 8'h01 : 8'h00;
              if (ILACE != 0) begin
                // Interlace_Flag in every line, FieldID_Flag changes at the VB-ID of the last active line of a field (Table 2-6)
                vbb = vbb | 8'h04 | ((fault == 8'd181) ? 8'h02 : ((y + 1 >= VH) ? ((fld != 0) ? 8'h02 : 8'h00) : ((fld != 0) ? 8'h00 : 8'h02)));
                if (fault == 8'd180 && frames == 1 && fld == 0 && y == 1) vbb = vbb & 8'hfb;   // the Interlace_Flag of one line (every lane and copy) is clear
              end
              if (fault == 8'd17 && !fdone) vbb = vbb | 8'h80;
              sym[q] = (cc == 0) ? {1'b0, vbb} : (cc == 1) ? 9'h045 : 9'd0;
            end else if (y == VH && (ILACE == 0 || fld == 1) && lc - tmsa(0) < MSA_LEN && fault != 8'd22) begin
              sym[q] = msa_sym(q, lc - tmsa(0));
            end else if (y == VH && (ILACE == 0 || fld == 1) && fault == 8'd22 && lc - tmsa(0) < MSA_LEN - 1) begin
              sym[q] = (lc - tmsa(0) == MSA_LEN - 2) ? {1'b1, K_SE} : msa_sym(q, lc - tmsa(0));
            end else if (PR != 0 && pr_send && lc >= tmsa(0) + pr_off && lc - tmsa(0) - pr_off < SDPR) begin
              sym[q] = sdp_sym(2, q, lc - tmsa(0) - pr_off);
            end else if (SDP != 0 && y == VH + 1 && lc - tmsa(0) < SDPR && !(SDP >= 2 && fault == 8'd115)) begin
              // SDP = 1: the Audio INFOFRAME SDP; SDP = 2: the Audio_TimeStamp SDP here (fault 115 leaves it out, DP-Q3), the INFOFRAME SDP in the next line
              sym[q] = sdp_sym((SDP >= 2) ? 1 : 0, q, lc - tmsa(0));
            end else if (SDP >= 2 && y == VH + 2 && lc - tmsa(0) < SDPR) begin
              sym[q] = sdp_sym(0, q, lc - tmsa(0));
            end else if (SDP == 2 && fault == 8'd117 && y == VH - 2 && lc - tmsa(0) < SDPR) begin
              // an INFOFRAME SDP in the horizontal blanking of an active line (DP-Q3: the audio SDPs belong in the vertical blanking)
              sym[q] = sdp_sym(0, q, lc - tmsa(0));
            end else if (SDP == 3 && y == VH + 3 && lc - tmsa(0) < SDPR) begin
              sym[q] = sdp_sym(4, q, lc - tmsa(0));                       // the AVI InfoFrame SDP v1.3
            end else if (SDP == 3 && y < VH && lc - tmsa(0) < SDPR) begin
              sym[q] = sdp_sym(3, q, lc - tmsa(0));                       // an Audio_Stream SDP in the horizontal blanking of every active line
            end else if (fault == 8'd24 && y == VH + 1 && lc == tmsa(0)) begin
              sym[q] = {1'b1, K_SS};
            end
          end
          if (lc == apl(0) + 3 && fault == 8'd16 && y == VH + 1) fdone = 1;
          if (lc == tmsa(0) - 1 && fault == 8'd17) fdone = 1;
          lc = lc + 1;
          if (lc >= lpn(0)) begin
            lc = 0;
            y = y + 1;
            if (y >= VT + (((ILACE == 1 && fld == 1) ? 1 : 0)) + (((fault == 8'd182 && ILACE != 0 && fld == 1) ? 1 : 0))) begin
              y = 0;
              if (ILACE != 0) begin
                fld = 1 - fld;
                if (fld == 0) frames = frames + 1;
              end else frames = frames + 1;
              if (PR != 0) begin
                if (pr_go && !pr_run) begin pr_run = 1; prf = 0; end
                else if (pr_run) prf = prf + 1;
              end
            end
          end
        end
        4'd10: begin
          // MTP header in slot 0 (SR every 1024 MTPs, the ACT sequence C0 C1 C1 C0 in four consecutive MTPHs, else 00h), VC payload data in the allocated slots, 00h elsewhere
          for (q = 0; q < 4; q = q + 1) sym[q] = 9'd0;
          slot0_now = (msl == 0);
          if (act_req) act_want = 1;
          if (msl == 0) begin
            for (mk_i = 0; mk_i < 4; mk_i = mk_i + 1) kcnt[mk_i] = 0;
            msym = 9'd0;
            if (!sr_sent || mpos >= 1024) begin
              mpos = 0;
              sr_sent = 1;
              mframes = mframes + 1;
              msym = {1'b1, 8'hbc};
            end else if (act_left > 0) begin
              mk_i = 4 - act_left;
              msym = {1'b1, kcode((mk_i == 1 || mk_i == 2) ? ((fault == 8'd36 && mk_i == 2) ? 0 : 1) : 0)};
              act_left = act_left - 1;
              if (act_left == 0 && fault != 8'd36) begin for (q = 0; q < 64; q = q + 1) actv[q] = stag[q]; vidx1 = 0; vidx2 = 0; end
            end else if (ecf_run > 0) begin
              // four ECFs: the eight bytes of the word, four times, in 32 consecutive MTPHs
              msym = {1'b0, ecf_b(32 - ecf_run)};
              ecf_run = ecf_run - 1;
              if (ecf_run == 0 && ecf_act_next) begin ecf_act_next = 0; act_left = 4; end
            end else if (act_want) begin
              act_ok = !(keepout(mpos) || keepout((mpos + 1) % 1024) || keepout((mpos + 2) % 1024) || keepout((mpos + 3) % 1024));
              if (MSTECF == 2) begin
                // the ECFs first, the ACT 32 MTPHs later (positions 3 .. 987 for the ECFs)
                act_ok = !(keepout((mpos + 32) % 1024) || keepout((mpos + 33) % 1024) || keepout((mpos + 34) % 1024) || keepout((mpos + 35) % 1024));
                if (act_ok && mpos >= 40) begin
                  act_want = 0;
                  ecf_act_next = 1;
                  ecf_run = 32;
                  msym = {1'b0, ecf_b(0)};
                  ecf_run = 31;
                end
              end else if (act_ok && mpos >= 40) begin
                act_want = 0;
                act_left = 3;
                msym = {1'b1, kcode(0)};
              end
            end else if (MSTECF != 0 && mpos == 988 && !(fault == 8'd111 && mframes >= 2)) begin
              ecf_run = 32;
              msym = {1'b0, ecf_b(0)};
              ecf_run = 31;
            end else if (fault == 8'd112 && MSTECF != 0 && mpos == 100 && !f112) begin
              f112 = 1;
              ecf_run = 32;
              msym = {1'b0, ecf_b(0)};
              ecf_run = 31;
            end
            sym[0] = msym;
          end else begin
            mdat = 8'd0;
            if (actv[msl] != 8'd0) begin
              mdat = (actv[msl] << 6) ^ kcnt[actv[msl]] ^ mtpn;
              kcnt[actv[msl]] = kcnt[actv[msl]] + 1;
            end
            sym[0] = {1'b0, mdat};
            if (MSTVID != 0 && actv[msl] != 8'd0) begin
              // video: the next symbol of the stream, control symbols as the index-coded K symbols of the slot model
              if (actv[msl] == 8'd1) begin sym[0] = mv_sym(1, vidx1); vidx1 = vidx1 + 1; end
              else begin sym[0] = mv_sym(2, vidx2); vidx2 = vidx2 + 1; end
            end
          end
          msl = msl + 1;
          if (msl == 64) begin msl = 0; mpos = mpos + 1; mtpn = mtpn + 1; end
        end
        default: ;
      endcase
      mst_mtp <= (g_mode == 4'd10) && slot0_now;
      if (g_mode != 4'd10) slot0_now = 1'b0;
      // ---- scrambler, skew and the outputs
      scr_on = (g_mode >= 4'd4 && g_mode <= 4'd6);
      for (q = 0; q < 4; q = q + 1) begin
        mk = scr_mask(lfsr[q]);
        outs[q] = sym[q];
        if (scr_on && !sym[q][8]) outs[q] = {1'b0, sym[q][7:0] ^ mk};
        srsym = sym[q][8] && sym[q][7:0] == K_SR;
        if (scr_on) lfsr[q] = scr_next(lfsr[q]);
        if (scr_on && srsym && (!enhf || hist[q][2])) lfsr[q] = 16'hffff;
        hist[q] = {hist[q][1:0], srsym};
      end
      end
      if (FEC == 0) begin
      // lane q is delayed by 2 q cycles
      for (q = 0; q < 4; q = q + 1) begin
        dly[q][0] = outs[q];
        // shift: dly[q][n] is the symbol n cycles ago
      end
      for (q = 0; q < 4; q = q + 1) begin
        ml_d[8 * q +: 8] <= (q == 0) ? outs[q][7:0] : dly[q][2 * q][7:0];
        ml_k[q] <= (q == 0) ? outs[q][8] : dly[q][2 * q][8];
        for (r2 = 7; r2 > 0; r2 = r2 - 1) dly[q][r2] = dly[q][r2 - 1];
      end
      end else begin
      // ---- the FEC encoder: the symbols of this cycle are the generator's (an LL position) or FEC control symbols
      for (fq = 0; fq < 4; fq = fq + 1) begin
        fcd[fq] = outs[fq][7:0];
        fck[fq] = outs[fq][8];
        case (fec_st)
          FS_EN: begin fcd[fq] = fseq_d(1'b1, fec_pos); fck[fq] = 1'b1; end
          FS_DIS: begin fcd[fq] = fseq_d(1'b0, fec_pos); fck[fq] = 1'b1; end
          FS_PM: begin fcd[fq] = (fault == 8'd81 && !f81) ? 8'hbc : 8'h3c; fck[fq] = 1'b1; end
          FS_PAR: begin
            fa = fq / 2;
            fck[fq] = 1'b0;
            if (fec_pos < FNP - 1) fcd[fq] = (LANES == 1) ? fec_pb_1l(fec_pos, fpe[0], fpo[0]) : (fq % 2 == 0) ? fec_pb_l0(fec_pos, fpe[fa], fpo[fa]) : fec_pb_l1(fec_pos, fpe[fa], fpo[fa]);
            else begin
              fby = (LANES == 1) ? fec_pb_1l(FNP - 1, fpe[0], fpo[0]) : (fq % 2 == 0) ? fec_pb_l0(FNP - 1, fpe[fa], fpo[fa]) : fec_pb_l1(FNP - 1, fpe[fa], fpo[fa]);
              fex = fby[3:0];
              fcd[fq] = cdadj_d(fex, rd_ll[fq] == rdq[fq]);
              if (fault == 8'd82 && !f82 && fq == 0 && fec_tot >= 1) begin fcd[fq] = 8'h63; f82 = 1'b1; end
            end
          end
          default: ;
        endcase
        if (fq < LANES) begin
          fenc = enc8(fcd[fq], fck[fq], rdq[fq]);
          rdq[fq] = fenc[10];
          fcode[fq] = fenc[9:0];
        end else fcode[fq] = 10'd0;
      end
      if (fec_st == FS_PM && fault == 8'd81) f81 = 1'b1;
      // the RS encoders take the codes of an LL position: encoder E of a pair the code of lane (pos mod 2) of the pair, O the code of the other lane
      if (fec_st == FS_LL && LANES == 1) begin
        // one lane (Table 3-13): E takes the even-numbered codes, O the odd-numbered ones
        fs0 = rev10(fcode[0]);
        rs_step(fec_pos % 2, fs0);
      end
      if (fec_st == FS_LL && LANES != 1) begin
        for (fa = 0; fa < LANES / 2; fa = fa + 1) begin
          fs0 = rev10(fcode[2 * fa + (fec_pos % 2)]);
          fs1 = rev10(fcode[2 * fa + ((fec_pos + 1) % 2)]);
          rs_step(2 * fa, fs0);
          rs_step(2 * fa + 1, fs1);
        end
      end
      // the state of the FEC encoder after this cycle
      case (fec_st)
        FS_OFF: if (fec_req && !fec_started) begin fec_st = FS_EN; fec_pos = 0; fec_started = 1'b1; end
        FS_EN: begin
          fec_pos = fec_pos + 1;
          if (fec_pos == FSEQ) begin
            fec_st = FS_LL; fec_pos = 0; fec_blk = 0; fec_tot = 0;
            for (fr = 0; fr < 16; fr = fr + 1) rsr[fr] = 10'd0;
          end
        end
        FS_LL: begin
          fec_pos = fec_pos + 1;
          if (fec_pos == FLL) begin
            rd_ll = rdq;
            for (fa = 0; fa < 2; fa = fa + 1) begin
              fpe[fa] = {rsr[8 * fa + 3], rsr[8 * fa + 2], rsr[8 * fa + 1], rsr[8 * fa + 0]};
              fpo[fa] = {rsr[8 * fa + 7], rsr[8 * fa + 6], rsr[8 * fa + 5], rsr[8 * fa + 4]};
            end
            if (fault == 8'd80 && !f80 && fec_tot >= 1) begin fpe[0] = fpe[0] ^ 40'h0000000400; f80 = 1'b1; end
            fec_pos = 0;
            fec_st = (fec_tot + 1 == FECBLKS) ? FS_DIS : FS_PAR;
          end
        end
        FS_PAR: begin
          fec_pos = fec_pos + 1;
          if (fec_pos == FNP) begin
            fec_tot = fec_tot + 1; fec_blk = fec_blk + 1; fec_pos = 0;
            for (fr = 0; fr < 16; fr = fr + 1) rsr[fr] = 10'd0;
            if (fec_blk == FPER) begin fec_st = FS_PM; fec_blk = 0; end else fec_st = FS_LL;
          end
        end
        FS_PM: begin fec_st = FS_LL; fec_pos = 0; end
        FS_DIS: begin
          fec_pos = fec_pos + 1;
          if (fec_pos == FSEQ) begin fec_st = FS_OFF; fec_done = 1'b1; fec_pos = 0; end
        end
        default: fec_st = FS_OFF;
      endcase
      // lane q is delayed by 2 q cycles (the FEC encoder sits before the skew insertion, DP2 Figure 3-17)
      for (q = 0; q < 4; q = q + 1) cdly[q][0] = fcode[q];
      for (q = 0; q < 4; q = q + 1) begin
        ml_c[10 * q +: 10] <= (q == 0) ? fcode[q] : cdly[q][2 * q];
        for (r2 = 7; r2 > 0; r2 = r2 - 1) cdly[q][r2] = cdly[q][r2 - 1];
      end
      ml_cv <= (g_mode != 4'd0) && (st != S_RST);
      end
      ml_on8 <= (g_mode != 4'd0) && (st != S_RST);
    end
  end

  // ---------------------------------------------------------------------------------------------------------------------------------
  // The 128b/132b main link at the 32-bit link symbol level (crates/dp/src/c128.rs Enc128): PHY sync symbols, CDI, per-lane scrambler,
  // 128b/132b_TPS1, 128b/132b_TPS2 and the idle stream after link training
  // ---------------------------------------------------------------------------------------------------------------------------------
  localparam [31:0] LT_RESET = 32'h33cccccc, POST_LT_RESET = 32'h33f0f0f0, SYNC_LT = 32'h333c3c3c;
  reg  [3:0]  g_gmode;                        // 0 off, 7 TPS1, 8 TPS2, 9 idle
  integer     gpos, gsync_k, gss_n;
  reg         gending, gpost, gfired, gfault_done;
  reg  [22:0] glfsr [0:3];
  reg  [31:0] gq [0:3][0:3];                  // the super symbol being sent: [symbol][lane]
  reg  [3:0]  gqcdi;
  reg  [31:0] gdly;                           // lane 1 delay (fault 56)
  reg         gsync_now, gctl_now;
  reg  [31:0] graw, gval, gmask;
  reg  [7:0]  gxy;
  reg         gbadxy;
  integer     gi, gl, gb;

  // ---------------------------------------------------------------------------------------------------------------------------------
  // The RS(198,194) FEC framer of the 128b/132b PHY layer (FEC128 = 1; DP2 3.5.2.11, 3.5.2.12, 3.5.2.13.1, 3.5.2.14, Table 3-27, crates/dp/src/fec128.rs). Per physical lane
  // it works bit by bit: the stream of the generator (the 1-bit CDI of a super symbol and its four 32-bit link symbols, bit 0 first) becomes the serial bits of an RS data block
  // (12 super symbols of 129 bits and four padded bits 0011b = 194 bytes; one lane: 24 super symbols, eight padded bits 33h, two interleaved encoders over the even and the odd
  // bytes), followed by the parity symbol, and the whole stream is pre-coded (btx[n] = a[n] xor btx[n-1], btx[-1] = 0). The CDI of the first super symbol of a block is XORed with
  // bit 0 of 333h, and so on (Table 3-25). The framer starts with the 1-bit CDI of the first super symbol after link training (RS Block[0] of PHY logical frame 0) and puts out 32
  // bits per lane per clock on ml_sb0..3 (ml_sbv = 1); a link symbol the generator has ready is taken only when there is room in the bit buffer, the FEC overhead (the padded bits
  // and the parity symbol) is what the link layer does not get (the generator stalls).
  //   90 one parity bit of block 20 flipped (DP-F12)   91 the encoder of block 20 gets the CDIs inverted (the CDI XOR pattern is not applied before encoding; DP-F12)
  //   92 the padded bits of block 20 are 0010b (DP-F13)
  // ---------------------------------------------------------------------------------------------------------------------------------
  localparam integer FSSB = (LANES == 1) ? 24 : 12;           // super symbols of a block (an interleaved block on one lane)
  localparam integer FBUF = 256;
  localparam integer FTARGET = 20;                            // the block (counted from the first one after link training) the faults 90 .. 92 are applied to
  reg  [4*FBUF-1:0] fr_buf;                                   // per lane FBUF bits, the next bit to put out at bit 0
  integer     fr_n [0:3];                                     // bits in the buffer
  reg  [7:0]  fr_re0 [0:3], fr_re1 [0:3], fr_re2 [0:3], fr_re3 [0:3];    // the encoder registers r0..r3 (even encoder)
  reg  [7:0]  fr_ro0 [0:3], fr_ro1 [0:3], fr_ro2 [0:3], fr_ro3 [0:3];    // the odd encoder (one lane)
  reg  [7:0]  fr_byte [0:3];
  integer     fr_bc [0:3];                                    // bits of the current RS data byte
  integer     fr_bi [0:3];                                    // RS data bytes of the block so far
  integer     fr_ss [0:3];                                    // super symbols of the block so far
  integer     fr_blk [0:3];                                   // blocks completed
  reg  [3:0]  fr_prev;                                        // btx of the last bit put out, per lane
  reg         fr_active, fr_want;
  reg  [31:0] fr_a;
  reg  [31:0] fr_o [0:3];
  reg         fp;
  reg  [7:0]  fr_g0, fr_g1, fr_g2, fr_g3;

  function [7:0] gf8m(input [7:0] a, input [7:0] b);
    integer i;
    reg [7:0] x, r;
    begin
      x = a; r = 8'd0;
      for (i = 0; i < 8; i = i + 1) begin
        if (b[i]) r = r ^ x;
        x = x[7] ? ((x << 1) ^ 8'h1d) : (x << 1);
      end
      gf8m = r;
    end
  endfunction

  // one RS data byte into the encoder of lane l (even or odd by the byte index on one lane)
  task automatic fr_enc(input integer l, input [7:0] d);
    reg [7:0] fb, n0, n1, n2, n3;
    begin
      if (LANES == 1 && fr_bi[l] % 2 == 1) begin
        fb = d ^ fr_ro3[l];
        n3 = fr_ro2[l] ^ gf8m(fr_g3, fb); n2 = fr_ro1[l] ^ gf8m(fr_g2, fb); n1 = fr_ro0[l] ^ gf8m(fr_g1, fb); n0 = gf8m(fr_g0, fb);
        fr_ro0[l] = n0; fr_ro1[l] = n1; fr_ro2[l] = n2; fr_ro3[l] = n3;
      end else begin
        fb = d ^ fr_re3[l];
        n3 = fr_re2[l] ^ gf8m(fr_g3, fb); n2 = fr_re1[l] ^ gf8m(fr_g2, fb); n1 = fr_re0[l] ^ gf8m(fr_g1, fb); n0 = gf8m(fr_g0, fb);
        fr_re0[l] = n0; fr_re1[l] = n1; fr_re2[l] = n2; fr_re3[l] = n3;
      end
      fr_bi[l] = fr_bi[l] + 1;
    end
  endtask

  // one bit of the RS data block: `wb` goes to the wire, `eb` to the encoder (they differ only in fault 91)
  task automatic fr_dbit(input integer l, input wb, input eb);
    begin
      fr_buf[FBUF * l + fr_n[l]] = wb;
      fr_n[l] = fr_n[l] + 1;
      fr_byte[l][fr_bc[l]] = eb;
      fr_bc[l] = fr_bc[l] + 1;
      if (fr_bc[l] == 8) begin fr_enc(l, fr_byte[l]); fr_bc[l] = 0; end
    end
  endtask

  // a bit that only goes to the wire (parity)
  task automatic fr_wbit(input integer l, input wb);
    begin
      fr_buf[FBUF * l + fr_n[l]] = wb;
      fr_n[l] = fr_n[l] + 1;
    end
  endtask

  task automatic fr_wbyte(input integer l, input [7:0] v);
    integer i;
    begin
      for (i = 0; i < 8; i = i + 1) fr_wbit(l, v[i]);
    end
  endtask

  // one link symbol of lane l (`first`: it opens a super symbol, `cdi` its raw CDI bit; `last`: it closes the RS data block)
  task automatic fr_word(input integer l, input [31:0] w, input first, input cdi, input last);
    integer i;
    reg cw, ce;
    reg [7:0] pb3, pb2, pb1, pb0;
    reg [3:0] pad4;
    reg [7:0] pad8;
    begin
      if (first) begin
        // the transmitted CDI: the raw one XORed with the 333h pattern (Table 3-25); fault 91: the encoder works on the inverted CDI
        cw = cdi ^ ((12'h333 >> (fr_ss[l] % 12)) & 1'b1);
        ce = (fault == 8'd91 && fr_blk[l] == FTARGET) ? ~cw : cw;
        fr_dbit(l, cw, ce);
      end
      for (i = 0; i < 32; i = i + 1) fr_dbit(l, w[i], w[i]);
      if (last) begin
        fr_ss[l] = fr_ss[l] + 1;
        if (fr_ss[l] == FSSB) begin
          pad4 = (fault == 8'd92 && fr_blk[l] == FTARGET) ? 4'b0010 : 4'b0011;
          pad8 = (fault == 8'd92 && fr_blk[l] == FTARGET) ? 8'h32 : 8'h33;
          if (LANES == 1) begin for (i = 0; i < 8; i = i + 1) fr_dbit(l, pad8[i], pad8[i]); end
          else begin for (i = 0; i < 4; i = i + 1) fr_dbit(l, pad4[i], pad4[i]); end
          // the parity symbol: P3 first (one lane: PE3 PO3 PE2 PO2 / PE1 PO1 PE0 PO0), bit 0 of each byte first
          if (LANES == 1) begin
            fr_wbyte(l, fr_re3[l]); fr_wbyte(l, fr_ro3[l]); fr_wbyte(l, fr_re2[l]); fr_wbyte(l, fr_ro2[l]);
            pb1 = fr_re1[l];
            if (fault == 8'd90 && fr_blk[l] == FTARGET) pb1 = pb1 ^ 8'h10;
            fr_wbyte(l, pb1); fr_wbyte(l, fr_ro1[l]); fr_wbyte(l, fr_re0[l]); fr_wbyte(l, fr_ro0[l]);
          end else begin
            pb3 = fr_re3[l]; pb2 = fr_re2[l]; pb1 = fr_re1[l]; pb0 = fr_re0[l];
            if (fault == 8'd90 && fr_blk[l] == FTARGET) pb1 = pb1 ^ 8'h10;
            fr_wbyte(l, pb3); fr_wbyte(l, pb2); fr_wbyte(l, pb1); fr_wbyte(l, pb0);
          end
          // the next block starts with cleared registers (3.5.2.11)
          fr_re0[l] = 8'd0; fr_re1[l] = 8'd0; fr_re2[l] = 8'd0; fr_re3[l] = 8'd0;
          fr_ro0[l] = 8'd0; fr_ro1[l] = 8'd0; fr_ro2[l] = 8'd0; fr_ro3[l] = 8'd0;
          fr_bi[l] = 0; fr_bc[l] = 0; fr_ss[l] = 0; fr_blk[l] = fr_blk[l] + 1;
        end
      end
    end
  endtask

  task automatic fr_reset;
    integer l;
    begin
      for (l = 0; l < 4; l = l + 1) begin
        fr_n[l] = 0; fr_bc[l] = 0; fr_bi[l] = 0; fr_ss[l] = 0; fr_blk[l] = 0;
        fr_re0[l] = 8'd0; fr_re1[l] = 8'd0; fr_re2[l] = 8'd0; fr_re3[l] = 8'd0;
        fr_ro0[l] = 8'd0; fr_ro1[l] = 8'd0; fr_ro2[l] = 8'd0; fr_ro3[l] = 8'd0;
        fr_byte[l] = 8'd0;
      end
      fr_buf = {(4 * FBUF){1'b0}};
      fr_prev = 4'd0;
      fr_active = 1'b0;
      fr_want = 1'b0;
    end
  endtask

  function [22:0] g_seed(input integer lane);
    g_seed = 23'h1dbfbc + lane[22:0];
  endfunction

  function [31:0] ctl_sym(input [3:0] value, input [3:0] vector);
    reg [7:0] b0;
    begin
      b0 = {vector, value};
      ctl_sym = {~b0, b0, ~b0, b0};
    end
  endfunction

  function [7:0] g_sup(input [7:0] code, input [7:0] rates);
    g_sup = (code == 8'd2) ? {7'd0, rates[1]} : (code == 8'd4) ? {7'd0, rates[2]} : (code == 8'd1) ? {7'd0, rates[0]} : 8'd0;
  endfunction

  function integer g_pos(input [7:0] c);
    g_pos = (c == 8'd2) ? 0 : (c == 8'd4) ? 1 : (c == 8'd1) ? 2 : 3;
  endfunction

  function [7:0] g_pick(input [7:0] maxr, input [7:0] rates);
    integer p;
    reg [7:0] c;
    begin
      g_pick = 8'd0;
      for (p = 0; p < 3; p = p + 1) begin
        c = (p == 0) ? 8'd2 : (p == 1) ? 8'd4 : 8'd1;
        if (p >= g_pos(maxr) && g_pick == 8'd0 && g_sup(c, rates) != 8'd0) g_pick = c;
      end
    end
  endfunction

  function [7:0] g_next(input [7:0] cur, input [7:0] rates);
    integer p;
    reg [7:0] c;
    begin
      g_next = 8'd0;
      for (p = 0; p < 3; p = p + 1) begin
        c = (p == 0) ? 8'd2 : (p == 1) ? 8'd4 : 8'd1;
        if (p > g_pos(cur) && g_next == 8'd0 && g_sup(c, rates) != 8'd0) g_next = c;
      end
    end
  endfunction

  // the 32 mask bits of the next link symbol of lane `ln` (bit 0 is the first LFSR output bit); advances the LFSR
  task automatic g_scr_mask(input integer ln);
    integer n2;
    reg o;
    begin
      gmask = 32'd0;
      for (n2 = 0; n2 < 32; n2 = n2 + 1) begin
        o = glfsr[ln][22];
        glfsr[ln] = {glfsr[ln][21:0], 1'b0};
        if (o) glfsr[ln] = glfsr[ln] ^ 23'h210125;
        gmask[n2] = o;
      end
    end
  endtask

  // ---- 128b/132b video (VIDEO = 1): the Link Layer frames of crates/dp/src/v128.rs link_frame (an LLCP and 1024 MTPs of 64 link symbol cycles; the stream owns the first VSLOTS
  // cycles of every MTP; the video frame is sent once per Link Layer frame, Active Video Fill in the allocated cycles after it, zero data link symbols in the others), mapped to the
  // PHY as DP2 3.5.2.7 .. 3.5.2.10 describe: conversion to LANES physical lanes, a PHY sync symbol in the first symbol of every 96th super symbol, intra-super-symbol shifting with the
  // symbol type vector, the CDI bit, the per-lane scrambler.
  localparam integer VR     = 4 / LANES;                       // link symbols per link layer cycle on a physical lane
  localparam integer VFRAME = 4 + 1024 * 64;                   // link symbol cycles of a Link Layer frame
  function integer c1t(input integer z);
    c1t = C1G - ((fault == 8'd213) ? 1 : 0);                     // fault 213: one time slot too few for PBN 400 in the table (DP-T19)
  endfunction
  function integer c1g(input integer z);
    c1g = c1t(0) - ((fault == 8'd211) ? 1 : 0);                  // fault 211: payload 2 starts one slot early: the table overlaps (DP-T16)
  endfunction
  localparam integer M128   = (MST != 0 && CODING != 0 && VIDEO != 0) ? 1 : 0;
  localparam integer PS100  = (MAXRATE == 2) ? ((LANES == 4) ? 17909 : (LANES == 2) ? 8955 : 4477) : (MAXRATE == 4) ? ((LANES == 4) ? 12089 : (LANES == 2) ? 6044 : 3022) : ((LANES == 4) ? 8955 : (LANES == 2) ? 4477 : 2239);
  localparam integer C1G    = (40000 + PS100 - 1) / PS100;     // time slots of VC payload 1 (PBN 400) and 2 (PBN 200) on a 128b/132b link (crates/dp/src/mst128.rs pbn_slots)
  localparam integer C2G    = (20000 + PS100 - 1) / PS100;
  reg         act_arm, llcp_act, alloc_on;                     // MST over 128b/132b: the ACT bit of the next LLCP, of the frame being sent, the allocation applies
  integer     fr_seen;
  localparam integer NST    = 78;                              // link symbol cycles of the video frame (v128::frame_cycles)
  reg         st_ctl [0:255];
  reg  [3:0]  st_val [0:255];
  reg  [127:0] st_w  [0:255];                                  // data words of lanes 3..0 (lane 0 in the low 32 bits)
  reg  [127:0] st_wa [0:255];                                  // the same with the defect of the fault `st_tag` selects (65 + tag, 0: none)
  reg  [3:0]  st_tag [0:255];
  integer     stb_n;
  reg         vc_ctl;
  reg  [3:0]  vc_val;
  reg  [127:0] vc_w;
  reg  [15:0] vtmf;                                            // bit 4 * lane + i = the type of symbol i of the super symbol being built on that lane (1 = control)
  integer     gp, vsrc, vo0, vo1, vo2, vo3;
  reg  [3:0]  tyv, vvec;
  reg         vany, vcd;
  reg  [31:0] vraw [0:15];                                     // per lane and symbol: the raw value (control symbol value in bits 3:0)
  integer     lj;                                              // link symbols sent since the video started (per physical lane)
  reg         vf72, vf73, vf74, vf75;
  reg  [3:0]  gcl;

  function [7:0] vpl(input integer i);
    vpl = (7 * i + 3) & 255;
  endfunction

  function [31:0] pack4(input [7:0] b0, input [7:0] b1, input [7:0] b2, input [7:0] b3);
    pack4 = {b3, b2, b1, b0};
  endfunction

  task automatic st_ctl_put(input [3:0] v);
    begin st_ctl[stb_n] = 1'b1; st_val[stb_n] = v; st_w[stb_n] = 128'd0; st_wa[stb_n] = 128'd0; st_tag[stb_n] = 4'd0; stb_n = stb_n + 1; end
  endtask

  task automatic st_data_put(input [127:0] w);
    begin st_ctl[stb_n] = 1'b0; st_val[stb_n] = 4'd0; st_w[stb_n] = w; st_wa[stb_n] = w; st_tag[stb_n] = 4'd0; stb_n = stb_n + 1; end
  endtask

  // the video frame as v128::frame_cycles: per line BE and the pixel data of an active line, BS, VB-ID; the MSA packet, the Audio_TimeStamp SDP and a 32 byte SDP in the blanking lines
  task automatic st_build(input integer sh, input integer base);
    integer y, s, k, ln, bi;
    reg [127:0] w, wa;
    reg [7:0] byt [0:23];
    reg [31:0] x32;
    reg [47:0] vf, vfa, af, afa;
    integer q2;
    begin
      stb_n = base;
      vf = 48'd148500000; vfa = 48'd148500000 * 102 / 100; af = 48'd512 * 48000; afa = 48'd512 * 48000 * 102 / 100;
      for (y = 0; y < VT; y = y + 1) begin
        if (y < VH) begin
          st_ctl_put(4'd8);
          for (s = 0; s < 6; s = s + 1) begin
            w = 128'd0;
            for (ln = 0; ln < 4; ln = ln + 1) begin
              for (k = 0; k < 8; k = k + 1) for (q2 = 0; q2 < 3; q2 = q2 + 1) byt[3 * k + q2] = pixel(4 * k + ln + sh, y, q2);
              x32 = pack4(byt[4 * s], byt[4 * s + 1], byt[4 * s + 2], byt[4 * s + 3]);
              w[32 * ln +: 32] = x32;
            end
            wa = w;
            wa[31:24] = 8'h55;
            st_data_put(w);
            if (s == 5) begin st_wa[stb_n - 1] = wa; st_tag[stb_n - 1] = 4'd1; end
          end
        end
        st_ctl_put(4'd2);
        x32 = (y + 1 >= VH) ? 32'd1 : 32'd0;
        st_data_put({4{x32}});
        if (y == 0) begin st_wa[stb_n - 1] = {4{x32 | 32'h100}}; st_tag[stb_n - 1] = 4'd3; end
        if (y == VH) begin
          // the MSA packet: SS SS, VFREQ[47:24] on lane 3, HTotal VTotal / HStart VStart / HWidth VHeight with VFREQ[23:0] on lane 3, HSP|HSW VSP|VSW
          st_ctl_put(4'd6);
          st_ctl_put(4'd6);
          st_data_put({pack4(vf[47:40], vf[39:32], vf[31:24], 8'd0), 96'd0});
          st_wa[stb_n - 1] = {pack4(vfa[47:40], vfa[39:32], vfa[31:24], 8'd0), 96'd0};
          st_tag[stb_n - 1] = 4'd6;
          st_data_put({pack4(vf[23:16], vf[15:8], vf[7:0], 8'h21), pack4(8'd0, 8'd32, 8'd0, 8'd6), pack4(8'd0, 8'd6, 8'd0, 8'd2), pack4(8'd0, 8'd48, 8'd0, 8'd9)});
          st_wa[stb_n - 1] = {pack4(vfa[23:16], vfa[15:8], vfa[7:0], 8'h21), pack4(8'd0, 8'd32, 8'd0, 8'd6), pack4(8'd0, 8'd6, 8'd0, 8'd2), pack4(8'd0, 8'd48, 8'd0, 8'd9)};
          st_tag[stb_n - 1] = 4'd6;
          st_data_put({32'd0, 32'd0, pack4(8'h80, 8'h01, 8'd0, 8'd0), pack4(8'h80, 8'h02, 8'd0, 8'd0)});
          st_ctl_put(4'd5);
        end
        if (y == VH + 1) begin
          // the Audio_TimeStamp SDP: header symbol, AFREQ[47:24], AFREQ[23:0] on all lanes
          st_ctl_put(4'd6);
          st_data_put({pack4(8'h48, 8'd0, 8'd0, 8'd0), pack4(8'h17, 8'd0, 8'd0, 8'd0), pack4(8'h01, 8'd0, 8'd0, 8'd0), pack4(8'h00, 8'd0, 8'd0, 8'd0)});
          x32 = pack4(af[47:40], af[39:32], af[31:24], 8'd0);
          st_data_put({4{x32}});
          st_wa[stb_n - 1] = {4{pack4(afa[47:40], afa[39:32], afa[31:24], 8'd0)}};
          st_tag[stb_n - 1] = 4'd5;
          x32 = pack4(af[23:16], af[15:8], af[7:0], 8'd0);
          st_data_put({4{x32}});
          st_wa[stb_n - 1] = {4{pack4(afa[23:16], afa[15:8], afa[7:0], 8'd0)}};
          st_tag[stb_n - 1] = 4'd5;
          st_ctl_put(4'd5);
        end
        if (y == VH + 2) begin
          // a 32 byte SDP: header symbol, per group of 16 payload bytes a data symbol and a zero symbol for the RS(15,13) parity positions
          st_ctl_put(4'd6);
          st_data_put({pack4(8'h48, 8'd0, 8'd0, 8'd0), pack4(8'h1b, 8'd0, 8'd0, 8'd0), pack4(8'h84, 8'd0, 8'd0, 8'd0), pack4(8'h00, 8'd0, 8'd0, 8'd0)});
          for (s = 0; s < 2; s = s + 1) begin
            w = 128'd0;
            for (ln = 0; ln < 4; ln = ln + 1) w[32 * ln +: 32] = pack4(vpl(16 * s + 4 * ln), vpl(16 * s + 4 * ln + 1), vpl(16 * s + 4 * ln + 2), vpl(16 * s + 4 * ln + 3));
            st_data_put(w);
            st_data_put(128'd0);
            if (s == 1) begin st_wa[stb_n - 1] = {32'd0, 32'd0, 32'd1, 32'd0}; st_tag[stb_n - 1] = 4'd4; end
          end
          st_ctl_put(4'd5);
        end
      end
    end
  endtask

  // the link symbol cycle `kk` of the Link Layer frame (sets vc_ctl, vc_val, vc_w)
  task automatic vcyc(input integer kc);
    integer b, mtp, s, p, kk;
    begin
      kk = kc % VFRAME;
      vc_ctl = 1'b0; vc_val = 4'd0; vc_w = 128'd0;
      if (kk == 0 && (kc / VFRAME) != fr_seen) begin
        // the frame boundary: the ACT bit of this LLCP (armed after the table update; fault 210: also in the second frame without a table update) and the allocation it triggers
        fr_seen = kc / VFRAME;
        llcp_act = act_arm || (fault == 8'd210 && fr_seen == 1);
        if (act_arm) begin alloc_on = 1'b1; act_arm = 1'b0; end
      end
      if (kk == 0) begin vc_ctl = 1'b1; vc_val = 4'd10; end                              // LLCP_MARKER
      else if (kk < 4) begin
        // LLCP data link symbols 0..2 (ACT and the HDCP indicator clear, the rest reserved zero); fault 64 sets bit 7 of data symbol 0
        if (kk == 1 && fault == 8'd64) vc_w = {4{32'h80}};
        if (kk == 1 && M128 != 0 && llcp_act) vc_w = {4{32'd1}};
      end else if (M128 != 0) begin
        // MST over 128b/132b: VC payload 1 in the slots 0 .. C1G - 1, VC payload 2 in the next C2G slots (fault 211: one slot more: the payloads overlap), zero in the rest;
        // an idle allocated slot carries VCPF (fault 212: Active Video Fill in stream 2)
        b = kk - 4; mtp = b / 64; s = b % 64;
        if (alloc_on && s < c1g(0)) begin
          p = mtp * c1g(0) + s;
          if (p < NST) begin vc_ctl = st_ctl[p]; vc_val = st_val[p]; vc_w = st_w[p]; end
          else begin vc_ctl = 1'b1; vc_val = 4'd9; end
        end else if (alloc_on && s >= c1g(0) && s < c1g(0) + C2G) begin
          p = mtp * C2G + (s - c1g(0));
          if (p < NST) begin vc_ctl = st_ctl[128 + p]; vc_val = st_val[128 + p]; vc_w = st_w[128 + p]; end
          else begin vc_ctl = 1'b1; vc_val = (fault == 8'd212) ? 4'd11 : 4'd9; end
        end
      end else begin
        b = kk - 4; mtp = b / 64; s = b % 64;
        if (s < VSLOTS) begin
          p = mtp * VSLOTS + s;
          if (p < NST) begin
            vc_ctl = st_ctl[p]; vc_val = st_val[p]; vc_w = st_w[p];
            if (st_tag[p] != 4'd0 && fault == 8'd65 + {4'd0, st_tag[p]}) vc_w = st_wa[p];
          end else begin vc_ctl = 1'b1; vc_val = 4'd11; end                              // Active Video Fill
        end else if (fault == 8'd65 && mtp == 3 && s == 63) vc_w = {32'd0, 32'hdead, 32'd0, 32'd0}; // lane 2 of the last cycle of MTP 3 (v128 Fault::UnallocNonZero)
      end
    end
  endtask

  function [7:0] xy3(input c1, input c2, input c3);
    case ({c3, c2, c1})
      3'b000: xy3 = 8'h54; 3'b001: xy3 = 8'h5e; 3'b010: xy3 = 8'haa; 3'b011: xy3 = 8'h22;
      3'b100: xy3 = 8'hab; 3'b101: xy3 = 8'hff; 3'b110: xy3 = 8'h55; default: xy3 = 8'h89;
    endcase
  endfunction

  initial begin
    st_build(0, 0);
    if (stb_n != NST) $display("DP SRC: the video table has %0d entries, %0d expected", stb_n, NST);
    st_build(8, 128);
    act_arm = 0; llcp_act = 0; alloc_on = 0; fr_seen = -1;
    lj = 0; vf72 = 0; vf73 = 0; vf74 = 0; vf75 = 0; gcl = 0;
  end

  initial begin
    g_gmode = 0; gpos = 0; gsync_k = 0; gss_n = 0; gending = 0; gpost = 0; gfired = 0; gfault_done = 0; gdly = 0; ml_on128 = 0;
    ml_w0 = 0; ml_w1 = 0; ml_w2 = 0; ml_w3 = 0; ml_cdi = 0; ml_cdiv = 0;
    ml_sb0 = 0; ml_sb1 = 0; ml_sb2 = 0; ml_sb3 = 0; ml_sbv = 0; ml_wv = 0;
    fr_g0 = 8'd64; fr_g1 = 8'd120; fr_g2 = 8'd54; fr_g3 = 8'd15;
    fr_reset;
    for (gl = 0; gl < 4; gl = gl + 1) glfsr[gl] = g_seed(gl);
  end

  always @(posedge lclk) begin
    if (CODING != 0) begin
      // ---- mode changes (Enc128::set_mode / apply)
      if (m_mode != g_gmode) begin
        if (g_gmode == 4'd8 && m_mode == 4'd9) gending = 1'b1;
        else if (g_gmode == 4'd9 && m_mode == 4'd11) begin
          // the idle stream goes over into the video stream at a super symbol boundary (PHY frame position and scrambler continue)
          if (gpos % 4 == 0) begin g_gmode = 4'd11; lj = 0; end
        end else begin
          g_gmode = m_mode;
          gending = 1'b0; gpos = 0; gsync_k = 0; gfault_done = 0; gq[0][0] = 32'd0;
          if (m_mode == 4'd8) gpost = 1'b0;
        end
      end
      ml_on128 <= (g_gmode != 4'd0);
      ml_wv <= 1'b0;
      if (FEC128 != 0) begin
        // ---- the FEC framer: 32 bits per lane per clock from the bit buffer (pre-coded), the generator is asked for a link symbol when there is room
        if (g_gmode < 4'd9) begin
          fr_reset;
          ml_sbv <= 1'b0;
        end else begin
          fr_active = 1'b1;
          if (fr_n[0] >= 32) begin
            for (gl = 0; gl < 4; gl = gl + 1) begin
              if (gl < LANES) begin
                fr_a = fr_buf[FBUF * gl +: 32];
                fp = fr_prev[gl];
                for (gb = 0; gb < 32; gb = gb + 1) begin
                  fp = fp ^ fr_a[gb];
                  fr_o[gl][gb] = fp;
                end
                fr_prev[gl] = fp;
                fr_buf[FBUF * gl +: FBUF] = fr_buf[FBUF * gl +: FBUF] >> 32;
                fr_n[gl] = fr_n[gl] - 32;
              end else fr_o[gl] = 32'd0;
            end
            ml_sb0 <= fr_o[0]; ml_sb1 <= fr_o[1]; ml_sb2 <= fr_o[2]; ml_sb3 <= fr_o[3];
            ml_sbv <= 1'b1;
          end else ml_sbv <= 1'b0;
          fr_want = (fr_n[0] <= 100);
        end
      end
      if (g_gmode == 4'd7) begin
        ml_wv <= 1'b1;
        ml_w0 <= (fault == 8'd57) ? 32'h55555557 : 32'h55555555;
        ml_w1 <= (fault == 8'd57) ? 32'h55555557 : 32'h55555555;
        ml_w2 <= (fault == 8'd57) ? 32'h55555557 : 32'h55555555;
        ml_w3 <= (fault == 8'd57) ? 32'h55555557 : 32'h55555555;
        ml_cdiv <= 4'd0;
        gqcdi = 4'd15;                            // no super symbol under way
      end else if (g_gmode >= 4'd8 && (FEC128 == 0 || g_gmode == 4'd8 || fr_want)) begin
        // ---- build the super symbol at its first cycle
        if (gpos % 4 == 0 && g_gmode == 4'd11) begin
          // ---- video: the link symbols of the four slots (the sync symbol takes slot 0 of the first super symbol of a PHY logical frame)
          gsync_now = (gpos % 384 == 0);
          for (gi = 0; gi < 4; gi = gi + 1) begin
            if (gi == 0 && gsync_now) begin
              for (gl = 0; gl < 4; gl = gl + 1) vtmf[4 * gl] = 1'b0;
            end else begin
              vcyc(lj / VR);
              for (gl = 0; gl < 4; gl = gl + 1) begin
                if (gl < LANES) begin
                  vtmf[4 * gl + gi] = vc_ctl;
                  vraw[4 * gl + gi] = vc_ctl ? {28'd0, vc_val} : vc_w[32 * (gl + LANES * (lj % VR)) +: 32];
                  if (fault == 8'd75 && !vf75 && gl == 1 && vc_ctl && vc_val == 4'd11) begin
                    vtmf[4 * gl + gi] = 1'b0; vraw[4 * gl + gi] = 32'd0; vf75 = 1'b1;
                  end
                end
              end
              lj = lj + 1;
            end
          end
          // per lane: the shift of the nearest control symbol to the front, the vector, the CDI, the scrambler
          for (gl = 0; gl < 4; gl = gl + 1) begin
            if (gl < LANES) begin
              tyv = vtmf[4 * gl +: 4];
              vany = (tyv != 4'd0);
              vo0 = 0; vo1 = 1; vo2 = 2; vo3 = 3;
              if (!gsync_now && vany && !tyv[0]) begin
                if (tyv[1]) begin vo0 = 1; vo1 = 0; vo2 = 2; vo3 = 3; end
                else if (tyv[2]) begin vo0 = 2; vo1 = 0; vo2 = 1; vo3 = 3; end
                else begin vo0 = 3; vo1 = 0; vo2 = 1; vo3 = 2; end
              end
              vvec = tyv;
              vcd = gsync_now | vany;
              if (fault == 8'd72 && !vf72 && gl == 0 && !gsync_now && tyv[0] && !tyv[1]) begin vvec = vvec | 4'b0010; vf72 = 1'b1; end
              if (fault == 8'd73 && !vf73 && gl == 0 && !gsync_now && tyv[0]) begin vcd = 1'b0; vf73 = 1'b1; end
              for (gp = 0; gp < 4; gp = gp + 1) begin
                vsrc = (gp == 0) ? vo0 : (gp == 1) ? vo1 : (gp == 2) ? vo2 : vo3;
                if (gsync_now && gp == 0) begin
                  gval = {xy3(vtmf[1], vtmf[2], vtmf[3]), ((gsync_k % 64 == 0) ? 24'h111111 : 24'h444444)};
                  if (gval[23:0] == 24'h111111) glfsr[gl] = g_seed(gl); else g_scr_mask(gl);
                end else begin
                  gval = vtmf[4 * gl + vsrc] ? ctl_sym(vraw[4 * gl + vsrc][3:0], vvec) : vraw[4 * gl + vsrc];
                  if (fault == 8'd74 && !vf74 && gl == 0 && gp == 0 && !gsync_now && tyv == 4'b1111) begin gval = gval ^ 32'h00000100; vf74 = 1'b1; end
                  g_scr_mask(gl);
                  gval = gval ^ gmask;
                end
                gq[gp][gl] = gval;
              end
              gcl[gl] = vcd;
            end else begin
              for (gp = 0; gp < 4; gp = gp + 1) gq[gp][gl] = 32'd0;
            end
          end
          if (gsync_now) gsync_k = gsync_k + 1;
        end else if (gpos % 4 == 0) begin
          gsync_now = (fault == 8'd53 && gpos >= 384) ? ((gpos - 384) % 380 == 0) : (gpos % 384 == 0);
          gctl_now = 1'b0;
          if (g_gmode == 4'd9 && !gsync_now && gpos > 0) begin
            gss_n = gss_n + 1;
            gctl_now = (gss_n % 8 == 0);
          end
          gbadxy = (fault == 8'd55 && !gfired && gsync_k > 0 && gsync_now && g_gmode == 4'd9);
          for (gi = 0; gi < 4; gi = gi + 1) begin
            for (gl = 0; gl < 4; gl = gl + 1) begin
              if (gl < LANES) begin
                if (gi == 0 && gsync_now) begin
                  if (g_gmode == 4'd8) begin
                    if (gending) graw = POST_LT_RESET;
                    else if (gsync_k == 0 || gsync_k % 16 == 0 || (fault == 8'd48 && gsync_k == 1)) graw = LT_RESET;
                    else if (fault == 8'd52 && gsync_k == 2) graw = 32'h33cccccd;
                    else graw = SYNC_LT;
                  end else if (gsync_k == 0) graw = POST_LT_RESET;
                  else begin
                    gxy = gbadxy ? 8'h5e : 8'h54;
                    graw = (gsync_k % 64 == 0) ? {gxy, 24'h111111} : {gxy, 24'h444444};
                  end
                  if (graw == LT_RESET || graw == POST_LT_RESET || graw[23:0] == 24'h111111) glfsr[gl] = g_seed(gl);
                  else begin g_scr_mask(gl); end
                  gval = graw;
                end else if (gctl_now) begin
                  gval = ctl_sym(4'b0111, (gi == 0) ? 4'b1111 : 4'd0);
                  if (fault == 8'd54 && !gfired && gi == 0) gval = gval ^ 32'h00000100;
                  g_scr_mask(gl);
                  gval = gval ^ gmask;
                end else begin
                  gval = (fault == 8'd50 && g_gmode == 4'd8 && gpos == 40 + gi) ? 32'h5a5a5a5a : 32'd0;
                  g_scr_mask(gl);
                  gval = gval ^ gmask;
                end
                gq[gi][gl] = gval;
              end else gq[gi][gl] = 32'd0;
            end
          end
          if (gbadxy || (fault == 8'd54 && gctl_now)) gfired = 1'b1;
          // CDI of the first symbol: 4 bits during training (0011b / 1100b), 1 bit afterwards
          if (g_gmode == 4'd8) gqcdi = (gsync_now || gctl_now) ? 4'hc : 4'h3;
          else gqcdi = {3'd0, (gsync_now || gctl_now)};
          if (fault == 8'd49 && g_gmode == 4'd8 && gpos == 8) gqcdi = 4'hc;
          if (gsync_now) begin
            gsync_k = gsync_k + 1;
          end
        end
        gi = gpos % 4;
        if (FEC128 != 0 && g_gmode >= 4'd9) begin
          // the link symbol goes to the FEC framer (per lane: the CDI bit of a super symbol and 32 bits)
          for (gl = 0; gl < 4; gl = gl + 1) begin
            if (gl < LANES) fr_word(gl, gq[gi][gl], gi == 0, (g_gmode == 4'd11) ? gcl[gl] : gqcdi[0], gi == 3);
          end
        end else begin
          ml_wv <= 1'b1;
          ml_w0 <= gq[gi][0];
          // fault 56: lane 1 one symbol late
          ml_w1 <= (fault == 8'd56) ? gdly : gq[gi][1];
          ml_w2 <= gq[gi][2];
          ml_w3 <= gq[gi][3];
          ml_cdiv <= (gi == 0) ? ((LANES == 4) ? 4'hf : (LANES == 2) ? 4'h3 : 4'h1) : 4'd0;
          ml_cdi <= (g_gmode == 4'd11) ? {3'd0, gcl[3], 3'd0, gcl[2], 3'd0, gcl[1], 3'd0, gcl[0]} : {4{gqcdi}};
        end
        gdly = gq[gi][1];
        gpos = gpos + 1;
        // the training pattern ends at the next sync position with POST_LT_SCRAMBLER_RESET
        if (gpos % 4 == 0 && gsync_now && g_gmode == 4'd8 && gending) begin
          gpost = 1'b1; gsync_k = 1; g_gmode = 4'd9; gending = 1'b0; gpos = 4;
        end
      end
    end
  end
endmodule
