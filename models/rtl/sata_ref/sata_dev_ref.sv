// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Independent reference of a Serial ATA 3.2 device written from the specification text (not from crates/sata): OOB detection and transmission, the device Phy
// initialization state machine with speed negotiation (8.4.3), the Link layer (9.6: idle, transmit, receive; HOLD, ALIGNP insertion, CONTP reception, scrambling with
// a serial Galois LFSR, the frame CRC) and a device transport / command layer: signature (11.2), SRST (11.4), IDENTIFY DEVICE (PIO data-in), SET FEATURES (auto-activate),
// FLUSH CACHE EXT, READ DMA EXT, WRITE DMA EXT, READ / WRITE FPDMA QUEUED (11.15 DFPDMAQ1 - DFPDMAQ10: up to 32 outstanding TAGs executed oldest first, DMA Setup FIS with
// auto-activate or DMA Activate, several Data FISes per transfer, one Set Device Bits FIS for every TAG completed since the last status) and WRITE SECTORS EXT (11.9
// DPIOO0 - DPIOO3: one PIO Setup and Data FIS per sector, Interrupt bit clear on the first block, final Register FIS). Not implemented (stated): queued command errors
// (DFPDMAQ11 / 13: a malformed command is answered with the Register FIS of DFPDMAQ12 only), NCQ NON-DATA, ATAPI, Partial / Slumber / DevSleep (PMREQ is answered with
// PMNAKP), CONTP transmission (CONTP reception is implemented). Defects are switched on with +SATA_RF_<Name> (tools/sata/ref_dev_faults.tsv). The characters come from
// sata_8b10b.sv, which tools/sata/gen_tables.py generates from Tables 87 and 88.
//
// Pins (one direction each way, clock = one OOB unit interval, 667 ps): burst, dwv (a Dword boundary), sym (character 0 in bits 9:0), mode (0 idle, 1 D10.2, 2 ALIGNP,
// 3 Link words), spd (1 .. 3).
`timescale 1ps/1ps

module sata_dev_ref #(parameter integer MAXGEN = 3) (
  input clk,
  input rx_burst, input rx_dwv, input [39:0] rx_sym, input [1:0] rx_mode, input [1:0] rx_spd,
  output reg tx_burst, output reg tx_dwv, output reg [39:0] tx_sym, output reg [1:0] tx_mode, output reg [1:0] tx_spd);

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // primitives (Table 92, byte 3 .. byte 0)
  localparam [31:0] P_SYNC = 32'hB5B5957C, P_ALIGN = 32'h7B4A4ABC, P_CONT = 32'h9999AA7C, P_EOF = 32'hD5D5B57C, P_HOLD = 32'hD5D5AA7C, P_HOLDA = 32'h9595AA7C,
                    P_PMACK = 32'h9595957C, P_PMNAK = 32'hF5F5957C, P_PMREQP = 32'h1717B57C, P_PMREQS = 32'h7575957C, P_RERR = 32'h5656B57C, P_RIP = 32'h5555B57C,
                    P_ROK = 32'h3535B57C, P_RRDY = 32'h4A4A957C, P_SOF = 32'h3737B57C, P_WTRM = 32'h5858B57C, P_XRDY = 32'h5757B57C, P_DMAT = 32'h3636B57C;

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // OOB detectors (7.7.1, Table 59 "shall detect" windows in clocks of 667 ps)
  reg rb_d = 1'b0;
  integer idle_cnt = 100000;
  integer r_n = 0, w_n = 0;
  reg det_reset = 1'b0, det_wake = 1'b0;
  always @(posedge clk) begin
    rb_d <= rx_burst;
    if (rx_burst && !rb_d) begin
      if (idle_cnt >= 456 && idle_cnt <= 503) r_n <= r_n + 1; else r_n <= 1;
      if (idle_cnt >= 152 && idle_cnt <= 167) w_n <= w_n + 1; else w_n <= 1;
    end
    if (rx_burst) idle_cnt <= 0;
    else begin
      if (rb_d) idle_cnt <= 1; else if (idle_cnt < 100000) idle_cnt <= idle_cnt + 1;
      if (rb_d) begin
        if (r_n >= 4) det_reset <= 1'b1;
        if (w_n >= 4) det_wake <= 1'b1;
      end
      if (idle_cnt >= 787) begin det_reset <= 1'b0; r_n <= 0; end
      if (idle_cnt >= 263) begin det_wake <= 1'b0; w_n <= 0; end
    end
  end

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // characters: encoder chain and decoders
  reg  [31:0] tx_w = P_SYNC;
  reg  [3:0]  tx_k = 4'b0001;
  reg         rd_cur = 1'b0;
  wire [9:0]  c0, c1, c2, c3;
  function automatic rda(input [9:0] c, input rd);
    integer n;
    begin
      n = c[0] + c[1] + c[2] + c[3] + c[4] + c[5] + c[6] + c[7] + c[8] + c[9];
      rda = (n == 5) ? rd : (n > 5);
    end
  endfunction
  wire rd1 = rda(c0, rd_cur);
  wire rd2 = rda(c1, rd1);
  wire rd3 = rda(c2, rd2);
  wire rd4 = rda(c3, rd3);
  sata_enc8b10b e0 (.kb({tx_k[0], tx_w[7:0]}),   .rd(rd_cur), .code(c0));
  sata_enc8b10b e1 (.kb({tx_k[1], tx_w[15:8]}),  .rd(rd1),    .code(c1));
  sata_enc8b10b e2 (.kb({tx_k[2], tx_w[23:16]}), .rd(rd2),    .code(c2));
  sata_enc8b10b e3 (.kb({tx_k[3], tx_w[31:24]}), .rd(rd3),    .code(c3));

  wire [8:0] kb0, kb1, kb2, kb3;
  wire kn0, kn1, kn2, kn3;
  sata_dec8b10b d0 (.code(rx_sym[9:0]),   .kb(kb0), .known(kn0));
  sata_dec8b10b d1 (.code(rx_sym[19:10]), .kb(kb1), .known(kn1));
  sata_dec8b10b d2 (.code(rx_sym[29:20]), .kb(kb2), .known(kn2));
  sata_dec8b10b d3 (.code(rx_sym[39:30]), .kb(kb3), .known(kn3));
  wire [31:0] rx_w = {kb3[7:0], kb2[7:0], kb1[7:0], kb0[7:0]};
  wire [3:0]  rx_k = {kb3[8], kb2[8], kb1[8], kb0[8]};
  wire        rx_ok = kn0 & kn1 & kn2 & kn3;

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // scrambler (9.5.1: x^16 + x^15 + x^13 + x^4 + 1, seed FFFFh, 32 bits per Dword, Galois form) and CRC (x^32 + x^26 + ... + 1, seed 52325032h)
  function automatic [47:0] scr_step(input [15:0] r);
    integer i;
    reg [15:0] s;
    reg [31:0] w;
    reg o;
    begin
      s = r;
      w = 32'd0;
      for (i = 0; i < 32; i = i + 1) begin
        o = s[15];
        s = {s[14:0], 1'b0};
        if (o) s = s ^ 16'hA011;
        w[i] = o;
      end
      scr_step = {s, w};
    end
  endfunction

  function automatic [31:0] crc_step(input [31:0] crc, input [31:0] d);
    integer i;
    reg [31:0] c;
    begin
      c = crc ^ d;
      for (i = 0; i < 32; i = i + 1) c = c[31] ? ((c << 1) ^ 32'h04C11DB7) : (c << 1);
      crc_step = c;
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // Phy (DP1 .. DP11)
  localparam [3:0] P_RESET = 0, P_COMINIT = 1, P_AWAITWAKE = 2, P_AWAITNOWAKE = 3, P_COMWAKE = 4, P_IDLE = 5, P_ALIGNS = 6, P_REDUCE = 7, P_READY = 8, P_ERROR = 9;
  reg [3:0] ps = P_RESET;
  integer ocnt = 0, nb = 0, por_cnt = 0, dwell = 0, align_seen = 0;
  reg [1:0] spd = MAXGEN;
  reg link_reset = 1'b1;           // pulses the Link and transport reset
  integer tick_cnt = 0;
  wire [31:0] per = (spd == 2'd3) ? 32'd10 : ((spd == 2'd2) ? 32'd20 : 32'd40);   // clocks per Dword
  wire in_stream = (ps == P_ALIGNS) || (ps == P_READY);
  wire step_now = in_stream && (tick_cnt == per - 2);
  wire emit_now = in_stream && (tick_cnt == per - 1);

  always @(posedge clk) begin
    link_reset <= 1'b0;
    if (in_stream) tick_cnt <= (tick_cnt == per - 1) ? 0 : tick_cnt + 1; else tick_cnt <= 0;
    tx_mode <= (ps == P_ALIGNS) ? 2'd2 : ((ps == P_READY) ? 2'd3 : 2'd0);
    tx_spd <= spd;
    if (det_reset && ps != P_RESET) begin
      ps <= P_RESET; link_reset <= 1'b1; tx_burst <= 1'b0; spd <= MAXGEN; por_cnt <= 6000;
    end else begin
      case (ps)
        P_RESET: begin
          tx_burst <= 1'b0;
          if (por_cnt < 6000) por_cnt <= por_cnt + 1;
          else if (!det_reset) begin ps <= P_COMINIT; ocnt <= 0; nb <= 0; end
          link_reset <= 1'b1;
        end
        P_COMINIT: begin                                  // DP2: six bursts of 160 clocks, gaps of 480
          tx_burst <= (ocnt < 160);
          if (ocnt == 160 + 480 - 1) begin ocnt <= 0; nb <= nb + 1; end else ocnt <= ocnt + 1;
          if (nb == 5 && ocnt == 160) begin ps <= P_AWAITWAKE; tx_burst <= 1'b0; end
        end
        P_AWAITWAKE: begin tx_burst <= 1'b0; if (det_wake) ps <= P_AWAITNOWAKE; end
        P_AWAITNOWAKE: begin tx_burst <= 1'b0; if (!det_wake) begin ps <= P_COMWAKE; ocnt <= 0; nb <= 0; end end
        P_COMWAKE: begin                                  // DP5: six bursts of 160 clocks, gaps of 160
          tx_burst <= (ocnt < 160);
          if (ocnt == 160 + 160 - 1) begin ocnt <= 0; nb <= nb + 1; end else ocnt <= ocnt + 1;
          if (nb == 5 && ocnt == 160) begin ps <= P_IDLE; ocnt <= 0; tx_burst <= 1'b0; end
        end
        P_IDLE: begin                                     // 175 ns of quiet (263 clocks) after the last COMWAKE burst
          tx_burst <= 1'b0;
          if (ocnt == 263) begin ps <= P_ALIGNS; dwell <= 0; align_seen <= 0; spd <= MAXGEN; end else ocnt <= ocnt + 1;
        end
        P_ALIGNS: begin                                   // DP6: ALIGNP at `spd` for 54.6 us (81 880 clocks)
          tx_burst <= 1'b0;
          dwell <= dwell + 1;
          if (rx_mode == 2'd2 && rx_spd == spd) align_seen <= align_seen + 1; else align_seen <= 0;
          if (align_seen >= 200) begin ps <= P_READY; link_reset <= 1'b1; end
          else if (dwell >= 81880) begin
            if (spd > 2'd1) begin ps <= P_REDUCE; ocnt <= 0; end else ps <= P_ERROR;
          end
        end
        P_REDUCE: begin                                   // DP10: quiet while the speed changes
          tx_burst <= 1'b0;
          if (ocnt == 80) begin spd <= spd - 2'd1; ps <= P_ALIGNS; dwell <= 0; align_seen <= 0; end else ocnt <= ocnt + 1;
        end
        P_READY: tx_burst <= 1'b0;
        default: tx_burst <= 1'b0;                       // DP11: error: quiescent until COMRESET
      endcase
    end
  end

  // debugging aid: +SATA_DBG prints the Phy and Link state changes
  integer dbgn = 0, dbgr = 0;
  reg dbg = 1'b0;
  reg [3:0] ps_d = 4'd0;
  reg [4:0] ls_d = 5'd0;
  initial dbg = $test$plusargs("SATA_DBG");
  always @(posedge clk) begin
    ps_d <= ps;
    ls_d <= ls;
    if (dbg && ps != ps_d) $display("SATA_DBG t=%0t phy %0d -> %0d spd=%0d det_reset=%0d det_wake=%0d", $time, ps_d, ps, spd, det_reset, det_wake);
    if (dbg && ls != ls_d) $display("SATA_DBG t=%0t link %0d -> %0d", $time, ls_d, ls);
    if (dbg && emit_now && ps == P_READY && dbgn < 40) begin dbgn <= dbgn + 1; $display("SATA_DBG t=%0t tx w=%h k=%b sym=%h", $time, tx_w, tx_k, {c3, c2, c1, c0}); end
    if (dbg && rx_dwv && rx_mode == 2'd3 && dbgr < 40) begin dbgr <= dbgr + 1; $display("SATA_DBG t=%0t rx w=%h k=%b ok=%b spd=%0d", $time, rx_w, rx_k, rx_ok, rx_spd); end
  end

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // the received Dword queue (ALIGNP are dropped here; the Link layer consumes one entry per Dword time)
  reg [31:0] q_w [0:3];
  reg [3:0]  q_k [0:3];
  integer q_cnt = 0;
  reg [31:0] last_w = P_SYNC;

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // Link layer
  localparam [4:0] L_IDLE = 0, L_XRDY = 1, L_SOF = 2, L_DATA = 3, L_HOLDA = 4, L_CRC = 5, L_EOFS = 6, L_WAIT = 7, L_RCHK = 8, L_RDATA = 9, L_RHOLD = 10, L_REOF = 11,
                   L_GCRC = 12, L_GEND = 13, L_BEND = 14, L_PMDENY = 15;
  reg [4:0] ls = L_IDLE;
  reg [31:0] txb [0:2111];
  reg [31:0] rxb [0:2111];
  integer txn = 0, txi = 0, rxn = 0;
  reg tx_req = 1'b0;
  reg tx_done = 1'b0;
  reg rx_fis = 1'b0;                   // pulses when a frame with a good CRC and a recognized type has been received
  reg [15:0] scr_t = 16'hFFFF, scr_r = 16'hFFFF;
  reg [31:0] crc_t = 32'h52325032, crc_r = 32'h52325032, crc_prev = 32'd0, lastd = 32'd0;
  integer since_align = 0, align_pend = 0;
  reg crc_good = 1'b0;
  reg [31:0] eff_w;
  reg [3:0]  eff_k;
  reg        eff_valid;
  integer popped = 0, push = 0, clr_q = 0;
  reg cont_on = 1'b0;
  reg [31:0] cont_w = P_SYNC;
  reg tx_go = 1'b0;
  reg [47:0] sc;
  reg [31:0] w32;

  always @(posedge clk) begin
    tx_done <= 1'b0;
    rx_fis <= 1'b0;
    popped = 0;
    clr_q = 0;
    if (link_reset || ps != P_READY) begin
      ls <= L_IDLE; clr_q = 1; tx_req <= 1'b0; since_align <= 0; align_pend <= 0;
      if (ps != P_ALIGNS && ps != P_READY) begin tx_w <= P_SYNC; tx_k <= 4'b0001; end
    end else if (step_now) begin
      if (align_pend > 0) begin
        tx_w <= P_ALIGN; tx_k <= 4'b0001; align_pend <= align_pend - 1;
      end else begin
        // the Dword this step consumes
        if (q_cnt > 0) begin
          eff_w = q_w[0]; eff_k = q_k[0]; eff_valid = 1'b1;
          q_w[0] <= q_w[1]; q_w[1] <= q_w[2]; q_w[2] <= q_w[3];
          q_k[0] <= q_k[1]; q_k[1] <= q_k[2]; q_k[2] <= q_k[3];
          popped = 1;
          last_w <= q_w[0];
        end else begin
          // an elastic buffer underrun repeats a sustained primitive and is neutral otherwise
          eff_w = last_w; eff_k = 4'b0001;
          eff_valid = (last_w == P_SYNC || last_w == P_XRDY || last_w == P_RRDY || last_w == P_HOLD || last_w == P_HOLDA || last_w == P_WTRM || last_w == P_RIP || last_w == P_ROK || last_w == P_RERR);
          if (!eff_valid) begin eff_w = 32'd0; eff_k = 4'b0000; end
        end
        since_align <= since_align + 1;
        if (since_align == 253) begin since_align <= 0; align_pend <= 2; end
        case (ls)
          L_IDLE: begin
            tx_w <= P_SYNC; tx_k <= 4'b0001;
            if (tx_req) ls <= L_XRDY;
            else if (eff_k == 4'b0001 && eff_w == P_XRDY) ls <= L_RCHK;
            else if (eff_k == 4'b0001 && (eff_w == P_PMREQP || eff_w == P_PMREQS)) ls <= L_PMDENY;
          end
          L_XRDY: begin
            tx_w <= P_XRDY; tx_k <= 4'b0001;
            if (eff_k == 4'b0001 && eff_w == P_RRDY) begin ls <= L_SOF; end
          end
          L_SOF: begin
            tx_w <= P_SOF; tx_k <= 4'b0001; ls <= L_DATA; txi <= 0; scr_t <= 16'hFFFF; crc_t <= 32'h52325032;
          end
          L_DATA, L_HOLDA: begin
            if (eff_k == 4'b0001 && eff_w == P_SYNC) begin
              ls <= L_IDLE; tx_req <= 1'b0; tx_w <= P_SYNC; tx_k <= 4'b0001;   // the receiver escaped
            end else if (ls == L_HOLDA && eff_k == 4'b0001 && eff_w == P_HOLD) begin
              tx_w <= P_HOLDA; tx_k <= 4'b0001;
            end else if (eff_k == 4'b0001 && eff_w == P_HOLD && txi < txn) begin
              ls <= L_HOLDA; tx_w <= P_HOLDA; tx_k <= 4'b0001;
            end else begin
              sc = scr_step(scr_t);
              scr_t <= sc[47:32];
              tx_w <= txb[txi] ^ sc[31:0]; tx_k <= 4'b0000;
              crc_t <= crc_step(crc_t, txb[txi]);
              txi <= txi + 1;
              ls <= (txi + 1 == txn) ? L_CRC : L_DATA;
            end
          end
          L_CRC: begin
            sc = scr_step(scr_t);
            scr_t <= sc[47:32];
            tx_w <= crc_t ^ sc[31:0]; tx_k <= 4'b0000;
            ls <= L_EOFS;
          end
          L_EOFS: begin tx_w <= P_EOF; tx_k <= 4'b0001; ls <= L_WAIT; end
          L_WAIT: begin
            tx_w <= P_WTRM; tx_k <= 4'b0001;
            if (eff_k == 4'b0001 && (eff_w == P_ROK || eff_w == P_RERR)) begin ls <= L_IDLE; tx_req <= 1'b0; tx_done <= 1'b1; end
            else if (eff_k == 4'b0001 && eff_w == P_SYNC) begin ls <= L_IDLE; tx_req <= 1'b0; tx_done <= 1'b1; end
          end
          L_RCHK: begin
            tx_w <= P_RRDY; tx_k <= 4'b0001;
            if (eff_k == 4'b0001 && eff_w == P_SOF) begin ls <= L_RDATA; rxn <= 0; scr_r <= 16'hFFFF; crc_r <= 32'h52325032; end
            else if (!(eff_k == 4'b0001 && eff_w == P_XRDY)) ls <= L_IDLE;
          end
          L_RDATA, L_RHOLD: begin
            tx_w <= (ls == L_RHOLD) ? P_HOLDA : P_RIP; tx_k <= 4'b0001;
            if (eff_k == 4'b0001 && eff_w == P_EOF) ls <= L_REOF;
            else if (eff_k == 4'b0001 && eff_w == P_SYNC) ls <= L_IDLE;
            else if (eff_k == 4'b0001 && eff_w == P_HOLD) ls <= L_RHOLD;
            else if (eff_k == 4'b0001 && eff_w == P_WTRM) ls <= L_BEND;
            else if (eff_k == 4'b0000 && eff_valid) begin
              // a data Dword: descramble, check the CRC as it goes
              sc = scr_step(scr_r);
              scr_r <= sc[47:32];
              w32 = eff_w ^ sc[31:0];
              rxb[rxn] <= w32;
              rxn <= rxn + 1;
              crc_prev <= crc_r;
              crc_r <= crc_step(crc_r, w32);
              lastd <= w32;
              ls <= L_RDATA;
            end else if (ls == L_RHOLD) ls <= L_RDATA;
          end
          L_REOF: begin
            tx_w <= P_RIP; tx_k <= 4'b0001;
            // the last Dword is the CRC: it equals the CRC of the Dwords before it
            if (rxn >= 2 && crc_prev == lastd) ls <= L_GCRC; else ls <= L_BEND;
          end
          L_GCRC: begin
            tx_w <= P_RIP; tx_k <= 4'b0001;
            // the type of the FIS must be recognized (Reg H2D of 5 Dwords, Data of 2 .. 2049 Dwords)
            if ((rxb[0][7:0] == 8'h27 && rxn == 6) || (rxb[0][7:0] == 8'h46 && rxn >= 3 && rxn <= 2050)) begin ls <= L_GEND; rx_fis <= 1'b1; end
            else ls <= L_BEND;
          end
          L_GEND: begin
            tx_w <= P_ROK; tx_k <= 4'b0001;
            if (eff_k == 4'b0001 && eff_w == P_SYNC) ls <= L_IDLE;
          end
          L_BEND: begin
            tx_w <= P_RERR; tx_k <= 4'b0001;
            if (eff_k == 4'b0001 && eff_w == P_SYNC) ls <= L_IDLE;
          end
          L_PMDENY: begin
            tx_w <= P_PMNAK; tx_k <= 4'b0001;
            if (!(eff_k == 4'b0001 && (eff_w == P_PMREQP || eff_w == P_PMREQS))) ls <= L_IDLE;
          end
          default: ls <= L_IDLE;
        endcase
      end
    end
    if (ps == P_ALIGNS) begin tx_w <= P_ALIGN; tx_k <= 4'b0001; end
    // the transport asks for a frame; the Link layer takes it in L_IDLE
    if (tx_go) tx_req <= 1'b1;
    // receive: capture every Dword of the Link stream, drop ALIGNP, queue the rest (after the pop of this clock)
    push = 0;
    if (rx_dwv && rx_mode == 2'd3 && ps == P_READY && !(rx_ok && rx_w == P_ALIGN && rx_k == 4'b0001)) begin
      if (rx_ok && rx_w == P_CONT && rx_k == 4'b0001) begin
        cont_on <= 1'b1;                                // CONTP (9.4.7): the Dwords that follow are junk and stand for the previous primitive
      end else begin
        if (rx_ok && rx_k == 4'b0001) begin cont_on <= 1'b0; cont_w <= rx_w; end   // any primitive ends the junk
        if ((q_cnt - popped) < 4) push = 1;
      end
    end
    if (push) begin
      if (cont_on && !(rx_ok && rx_k == 4'b0001)) begin
        q_w[q_cnt - popped] <= cont_w;
        q_k[q_cnt - popped] <= 4'b0001;
      end else begin
        q_w[q_cnt - popped] <= rx_ok ? rx_w : 32'hFFFFFFFF;
        q_k[q_cnt - popped] <= rx_ok ? rx_k : 4'b1111;
      end
    end
    q_cnt <= clr_q ? 0 : (q_cnt - popped + push);
  end

  // emission of a Dword every `per` clocks
  always @(posedge clk) begin
    tx_dwv <= emit_now;
    if (emit_now) begin
      tx_sym <= {c3, c2, c1, c0};
      rd_cur <= rd4;
    end
    if (!in_stream) rd_cur <= 1'b0;
  end

  // ---------------------------------------------------------------------------------------------------------------------------------------------------------------
  // device transport and command layer
  localparam [4:0] T_SIG = 0, T_IDLE = 1, T_TX = 2, T_WDATA = 3, T_RDMA = 4, T_PIODATA = 5, T_NQ_RDATA = 6, T_NQ_ACT = 7, T_NQ_WDATA = 8,
                   T_PO_SETUP = 9, T_PO_DATA = 10, T_PO_STATUS = 11;
  reg [4:0] ts = T_SIG;
  reg [4:0] after_tx = T_IDLE;

  // Native Command Queuing (11.15, 13.6): a queue of commands in arrival order (the device executes them oldest first, so a read after a write of the same
  // sectors sees the data), the TAGs that completed since the last status return (ACT bits) and the command being executed.
  localparam integer THINK = 1500;     // clocks of quiet after the last command before the first data phase (lets several commands pile up)
  reg [15:0] nq_cnt [0:31];
  reg [15:0] nq_lba [0:31];
  reg        nq_wr  [0:31];
  reg [4:0]  nq_fifo [0:31];
  integer nq_n = 0, nq_h = 0, quiet = 0;
  reg [31:0] nq_busy = 32'd0, act_done = 32'd0;
  reg [4:0] cur_tag = 5'd0;
  integer cur_rem = 0, cur_off = 0, cur_base = 0, nn = 0, nt = 0;
  // PIO data-out (11.9): blocks of one sector
  integer po_n = 0, po_i = 0, po_base = 0;
  // the latched command FIS (a command can arrive while the device is in the middle of a data phase)
  reg cmd_pend = 1'b0;
  reg [31:0] cb0 = 32'd0, cb1 = 32'd0, cb2 = 32'd0, cb3 = 32'd0;
  // defects of the device (one switch per defect, +SATA_RF_<Name>): each breaks exactly one rule of crates/sata
  reg f_ack_irq = 1'b0, f_ack_busy = 1'b0, f_setup_buf = 1'b0, f_setup_irq = 1'b0, f_stray = 1'b0, f_auto_unasked = 1'b0, f_rd_auto = 1'b0, f_zero_cnt = 1'b0;
  reg f_pio_first_irq = 1'b0, f_pio_last_noirq = 1'b0, f_pio_busy = 1'b0, f_pio_nodrq = 1'b0, f_pio_estat = 1'b0, f_pio_count = 1'b0;
  initial begin
    f_ack_irq = $test$plusargs("SATA_RF_NcqAckInterrupt");
    f_ack_busy = $test$plusargs("SATA_RF_NcqAckBusy");
    f_setup_buf = $test$plusargs("SATA_RF_NcqSetupWrongBuffer");
    f_setup_irq = $test$plusargs("SATA_RF_NcqSetupInterrupt");
    f_stray = $test$plusargs("SATA_RF_NcqStatusStrayTag");
    f_auto_unasked = $test$plusargs("SATA_RF_AutoActivateUnasked");
    f_rd_auto = $test$plusargs("SATA_RF_NcqReadAutoActivate");
    f_zero_cnt = $test$plusargs("SATA_RF_NcqSetupZeroCount");
    f_pio_first_irq = $test$plusargs("SATA_RF_PioOutFirstIrq");
    f_pio_last_noirq = $test$plusargs("SATA_RF_PioOutLastNoIrq");
    f_pio_busy = $test$plusargs("SATA_RF_PioOutSetupBusy");
    f_pio_nodrq = $test$plusargs("SATA_RF_PioOutSetupNoDrq");
    f_pio_estat = $test$plusargs("SATA_RF_PioOutEStatusIdle");
    f_pio_count = $test$plusargs("SATA_RF_PioOutCountWrong");
  end
  reg [7:0] cmd = 8'h00;
  reg [47:0] lba = 48'd0;
  reg [15:0] cnt = 16'd0;
  integer rem = 0, chunk = 0, k = 0, j = 0;
  reg feat_auto = 1'b0;
  reg srst = 1'b0;
  reg sig_pending = 1'b1;
  reg [31:0] mem [0:32767];

  function automatic [15:0] idw(input integer i);
    reg [15:0] v;
    begin
      v = 16'h0000;
      case (i)
        0: v = 16'h0040;
        49: v = 16'h0300;
        60: v = 16'h0100;               // 256 sectors
        75: v = 16'd31;                 // 32 queued commands (13.2.2.16)
        76: v = ((MAXGEN == 3) ? 16'h000E : ((MAXGEN == 2) ? 16'h0006 : 16'h0002)) | 16'h0100;   // speeds + NCQ supported (13.2.2.17)
        77: v = {13'd0, spd[1:0], 1'b0};
        78: v = 16'h0004;               // DMA Setup auto-activate supported (13.2.2.19)
        79: v = {13'd0, feat_auto, 2'b00};   // ... and enabled (13.2.2.20)
        83: v = 16'h0400;
        88: v = 16'h003F;
        100: v = 16'h0100;
        222: v = 16'h1020;
        default: v = 16'h0000;
      endcase
      idw = v;
    end
  endfunction

  reg [31:0] cbx [0:4];
  reg [4:0] dtag;
  reg [31:0] ack_w0;
  always @(posedge clk) begin
    tx_go <= 1'b0;
    if (link_reset || ps != P_READY) begin
      ts <= T_SIG; sig_pending <= 1'b1; srst <= 1'b0; feat_auto <= 1'b0;
      nq_n <= 0; nq_h <= 0; nq_busy <= 32'd0; act_done <= 32'd0; cmd_pend <= 1'b0;
    end else begin
      if (tx_done && ts == T_TX) ts <= after_tx;
      // a Register Host to Device FIS is kept until the device is idle
      if (rx_fis && rxb[0][7:0] == 8'h27) begin
        cmd_pend <= 1'b1;
        cbx[0] <= rxb[0]; cbx[1] <= rxb[1]; cbx[2] <= rxb[2]; cbx[3] <= rxb[3]; cbx[4] <= rxb[4];
      end
      case (ts)
        T_SIG: if (!tx_req && ls == L_IDLE && !tx_done) begin
          // 11.2: Register Device to Host FIS, Count 01h, LBA 01h 00h 00h, Error 01h, Status 00h
          txb[0] <= {8'h01, 8'h00, 8'h00, 8'h34}; txb[1] <= 32'h00000001; txb[2] <= 32'd0; txb[3] <= 32'h00000001; txb[4] <= 32'd0; txn <= 5; tx_go <= 1'b1;
          ts <= T_TX; after_tx <= T_IDLE; sig_pending <= 1'b0;
        end
        T_IDLE: begin
          if (quiet < 100000) quiet <= quiet + 1;
          if (cmd_pend) begin
          cmd_pend <= 1'b0; quiet <= 0;
          if (cbx[0][7:0] == 8'h27) begin
            cmd <= cbx[0][23:16];
            lba <= {cbx[2][23:16], cbx[2][15:8], cbx[2][7:0], cbx[1][23:16], cbx[1][15:8], cbx[1][7:0]};
            cnt <= cbx[3][15:0];
            if (!cbx[0][15]) begin
              // Device Control register: SRST (13.1.2)
              if (cbx[3][31:24] & 8'h04) begin srst <= 1'b1; feat_auto <= 1'b0; nq_n <= 0; nq_h <= 0; nq_busy <= 32'd0; act_done <= 32'd0; end
              else if (srst) begin srst <= 1'b0; ts <= T_SIG; end
            end else begin
              case (cbx[0][23:16])
                8'hEC: begin                                     // IDENTIFY DEVICE: PIO Setup then one Data FIS
                  txb[0] <= {8'h00, 8'h58, 8'h60, 8'h5F}; txb[1] <= 32'h40000000; txb[2] <= 32'd0; txb[3] <= {8'h50, 8'h00, 16'h0000}; txb[4] <= 32'd512; txn <= 5; tx_go <= 1'b1;
                  ts <= T_TX; after_tx <= T_PIODATA;
                end
                8'hEF, 8'hEA: begin                              // SET FEATURES, FLUSH CACHE EXT
                  if (cbx[0][23:16] == 8'hEF && cbx[0][31:24] == 8'h10 && cbx[3][7:0] == 8'h02) feat_auto <= 1'b1;
                  if (cbx[0][23:16] == 8'hEF && cbx[0][31:24] == 8'h90 && cbx[3][7:0] == 8'h02) feat_auto <= 1'b0;
                  txb[0] <= {8'h00, 8'h50, 8'h40, 8'h34}; txb[1] <= {8'h40, 24'h000000}; txb[2] <= 32'd0; txb[3] <= {16'h0000, cbx[3][15:0]}; txb[4] <= 32'd0; txn <= 5; tx_go <= 1'b1;
                  ts <= T_TX; after_tx <= T_IDLE;
                end
                8'h60, 8'h61: begin                              // READ / WRITE FPDMA QUEUED (13.6.4, 13.6.5): TAG in Count(7:3), sector count in Features
                  dtag = cbx[3][7:3];
                  if (nq_busy[dtag] || nq_n >= 32 || cbx[0][23:16] == 8'h00) begin
                    // DFPDMAQ12: a malformed command (a TAG in use): ERR, Interrupt, BSY and DRQ clear, Error 04h
                    txb[0] <= {8'h04, 8'h51, 8'h40, 8'h34};
                  end else begin
                    // DFPDMAQ1 / DFPDMAQ2: queue the command, then Register Device to Host with BSY, DRQ and I clear
                    nq_cnt[dtag] <= {cbx[2][31:24], cbx[0][31:24]};
                    nq_lba[dtag] <= cbx[1][15:0];
                    nq_wr[dtag] <= (cbx[0][23:16] == 8'h61);
                    nq_fifo[(nq_h + nq_n) % 32] <= dtag;
                    nq_n <= nq_n + 1;
                    nq_busy[dtag] <= 1'b1;
                    txb[0] <= {8'h00, f_ack_busy ? 8'hD0 : 8'h50, f_ack_irq ? 8'h40 : 8'h00, 8'h34};
                  end
                  txb[1] <= cbx[1]; txb[2] <= {8'h00, cbx[2][23:0]}; txb[3] <= {16'h0000, cbx[3][15:0]}; txb[4] <= 32'd0; txn <= 5; tx_go <= 1'b1;
                  ts <= T_TX; after_tx <= T_IDLE;
                end
                8'h34: begin                                     // WRITE SECTORS EXT (PIO data-out, DPIOO0)
                  po_n <= (cbx[3][15:0] == 16'd0) ? 65536 : cbx[3][15:0]; po_i <= 0; po_base <= {cbx[1][7:0], 7'd0};
                  ts <= T_PO_SETUP;
                end
                8'h25: begin                                     // READ DMA EXT
                  rem <= (cbx[3][15:0] == 16'd0) ? 65536 : cbx[3][15:0]; ts <= T_RDMA; j <= 0;
                end
                8'h35: begin                                     // WRITE DMA EXT
                  rem <= (cbx[3][15:0] == 16'd0) ? 65536 : cbx[3][15:0]; j <= 0;
                  txb[0] <= 32'h00000039; txn <= 1; tx_go <= 1'b1; ts <= T_TX; after_tx <= T_WDATA;
                end
                default: begin                                   // unsupported: ABRT
                  txb[0] <= {8'h04, 8'h51, 8'h40, 8'h34}; txb[1] <= {8'h40, 24'h000000}; txb[2] <= 32'd0; txb[3] <= {16'h0000, cbx[3][15:0]}; txb[4] <= 32'd0; txn <= 5; tx_go <= 1'b1;
                  ts <= T_TX; after_tx <= T_IDLE;
                end
              endcase
            end
          end
          end else if (nq_n > 0 && quiet >= THINK && !tx_req && ls == L_IDLE && !tx_done) begin
            // execute the oldest queued command: DFPDMAQ3 (read) / DFPDMAQ4 .. 6 (write) transmit the DMA Setup FIS with the Buffer Identifier = TAG
            nt = nq_fifo[nq_h];
            cur_tag <= nt[4:0]; nq_h <= (nq_h + 1) % 32; nq_n <= nq_n - 1;
            cur_rem <= (f_zero_cnt && !nq_wr[nt]) ? 0 : nq_cnt[nt] * 128; cur_off <= 0; cur_base <= {nq_lba[nt][7:0], 7'd0};
            // byte 1 of the FIS: A (bit 7), I (bit 6), D (bit 5)
            txb[0] <= {16'h0000, nq_wr[nt] ? ((feat_auto || f_auto_unasked) ? 8'h80 : 8'h00) : (8'h20 | (f_rd_auto ? 8'h80 : 8'h00)), 8'h41} | (f_setup_irq ? 32'h4000 : 32'd0);
            txb[1] <= {27'd0, nt[4:0]} | (f_setup_buf ? 32'h20 : 32'd0); txb[2] <= 32'd0; txb[3] <= 32'd0; txb[4] <= 32'd0;
            txb[5] <= (f_zero_cnt && !nq_wr[nt]) ? 32'd0 : {nq_cnt[nt], 9'd0}; txb[6] <= 32'd0; txn <= 7; tx_go <= 1'b1;
            ts <= T_TX;
            after_tx <= nq_wr[nt] ? ((feat_auto || f_auto_unasked) ? T_NQ_WDATA : T_NQ_ACT) : T_NQ_RDATA;
          end else if (act_done != 32'd0 && nq_n == 0 && !tx_req && ls == L_IDLE && !tx_done) begin
            // DFPDMAQ10: Set Device Bits with ERR clear, I set and the ACT bit of every TAG that completed since the last status return
            txb[0] <= {8'h00, 8'h50, 8'h40, 8'hA1}; txb[1] <= act_done | (f_stray ? 32'h80000000 : 32'd0); txn <= 2; tx_go <= 1'b1;
            act_done <= 32'd0; ts <= T_TX; after_tx <= T_IDLE;
          end
        end
        T_NQ_RDATA: if (!tx_req && ls == L_IDLE && !tx_done) begin       // DFPDMAQ8: Data FISes until the transfer count is exhausted
          if (cur_rem == 0) begin
            act_done[cur_tag] <= 1'b1; nq_busy[cur_tag] <= 1'b0; ts <= T_IDLE; quiet <= THINK;
          end else begin
            nn = (cur_rem > 2048) ? 2048 : cur_rem;
            txb[0] <= 32'h00000046;
            for (k = 0; k < 2048; k = k + 1) if (k < nn) txb[k + 1] <= mem[cur_base + cur_off + k];
            txn <= nn + 1; tx_go <= 1'b1; cur_rem <= cur_rem - nn; cur_off <= cur_off + nn; ts <= T_TX; after_tx <= T_NQ_RDATA;
          end
        end
        T_NQ_ACT: if (!tx_req && ls == L_IDLE && !tx_done) begin         // DFPDMAQ7: DMA Activate
          txb[0] <= 32'h00000039; txn <= 1; tx_go <= 1'b1; ts <= T_TX; after_tx <= T_NQ_WDATA;
        end
        T_NQ_WDATA: if (rx_fis && rxb[0][7:0] == 8'h46) begin            // DFPDMAQ9: Data FIS from the host
          nn = rxn - 2;
          for (k = 0; k < 2048; k = k + 1) if (k < nn) mem[cur_base + cur_off + k] <= rxb[k + 1];
          cur_off <= cur_off + nn;
          if (cur_rem <= nn) begin
            cur_rem <= 0; act_done[cur_tag] <= 1'b1; nq_busy[cur_tag] <= 1'b0; ts <= T_IDLE; quiet <= THINK;
          end else begin
            cur_rem <= cur_rem - nn; ts <= T_NQ_ACT;
          end
        end
        T_PO_SETUP: if (!tx_req && ls == L_IDLE && !tx_done) begin       // DPIOO1: PIO Setup, D = 0, DRQ set, BSY clear; ending status BSY set, DRQ clear
          // byte 1: I (bit 6), D (bit 5); the Interrupt bit is clear on the first block and set on the others
          txb[0] <= {8'h00, f_pio_busy ? 8'hD8 : (f_pio_nodrq ? 8'h50 : 8'h58), ((po_i == 0) ? (f_pio_first_irq ? 8'h40 : 8'h00) : 8'h40), 8'h5F};
          txb[1] <= cbx[1]; txb[2] <= {8'h00, cbx[2][23:0]}; txb[3] <= {f_pio_estat ? 8'h50 : 8'hD0, 8'h00, cbx[3][15:0]};
          txb[4] <= {16'h0000, f_pio_count ? 16'd256 : 16'd512}; txn <= 5; tx_go <= 1'b1;
          ts <= T_TX; after_tx <= T_PO_DATA;
        end
        T_PO_DATA: if (rx_fis && rxb[0][7:0] == 8'h46) begin             // DPIOO2: the Data FIS of the block
          for (k = 0; k < 128; k = k + 1) mem[po_base + po_i * 128 + k] <= rxb[k + 1];
          po_i <= po_i + 1;
          ts <= (po_i + 1 >= po_n) ? T_PO_STATUS : T_PO_SETUP;
        end
        T_PO_STATUS: if (!tx_req && ls == L_IDLE && !tx_done) begin      // DPIOO3: Register Device to Host with the Interrupt bit set
          txb[0] <= {8'h00, 8'h50, f_pio_last_noirq ? 8'h00 : 8'h40, 8'h34}; txb[1] <= cbx[1]; txb[2] <= {8'h00, cbx[2][23:0]}; txb[3] <= {16'h0000, cbx[3][15:0]}; txb[4] <= 32'd0;
          txn <= 5; tx_go <= 1'b1; ts <= T_TX; after_tx <= T_IDLE;
        end
        T_PIODATA: if (!tx_req && ls == L_IDLE && !tx_done) begin
          txb[0] <= 32'h00000046;
          for (k = 0; k < 128; k = k + 1) txb[k + 1] <= {idw(2 * k + 1), idw(2 * k)};
          txn <= 129; tx_go <= 1'b1; ts <= T_TX; after_tx <= T_IDLE;
        end
        T_RDMA: if (!tx_req && ls == L_IDLE && !tx_done) begin
          if (rem == 0) begin
            txb[0] <= {8'h00, 8'h50, 8'h40, 8'h34}; txb[1] <= {8'h40, lba[23:0]}; txb[2] <= {8'h00, lba[47:24]}; txb[3] <= {16'h0000, cnt}; txb[4] <= 32'd0; txn <= 5; tx_go <= 1'b1;
            ts <= T_TX; after_tx <= T_IDLE;
          end else begin
            chunk = (rem > 16) ? 16 : rem;
            txb[0] <= 32'h00000046;
            for (k = 0; k < 2048; k = k + 1) if (k < chunk * 128) txb[k + 1] <= mem[{lba[7:0], 7'd0} + (j * 128) + k];
            txn <= chunk * 128 + 1; tx_go <= 1'b1; rem <= rem - chunk; j <= j + chunk; ts <= T_TX; after_tx <= T_RDMA;
          end
        end
        T_WDATA: if (rx_fis && rxb[0][7:0] == 8'h46) begin
          chunk = (rxn - 2) / 128;
          for (k = 0; k < 2048; k = k + 1) if (k < (rxn - 2)) mem[{lba[7:0], 7'd0} + (j * 128) + k] <= rxb[k + 1];
          j <= j + chunk;
          if (rem <= chunk) begin
            rem <= 0;
            txb[0] <= {8'h00, 8'h50, 8'h40, 8'h34}; txb[1] <= {8'h40, lba[23:0]}; txb[2] <= {8'h00, lba[47:24]}; txb[3] <= {16'h0000, cnt}; txb[4] <= 32'd0; txn <= 5; tx_go <= 1'b1;
            ts <= T_TX; after_tx <= T_IDLE;
          end else begin
            rem <= rem - chunk;
            txb[0] <= 32'h00000039; txn <= 1; tx_go <= 1'b1; ts <= T_TX; after_tx <= T_WDATA;
          end
        end
        default: ;
      endcase
    end
  end
endmodule
