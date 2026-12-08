// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// HMC cube reference (HMC 2.1): training responder, power-state pins, a link end (hmc_link.sv) and the request execution (address map, memory, atomics, MODE registers),
// written independently of crates/hmc. One beat per clock per direction: k = 0 idle, 1 PRBS, 2 TS1, 3 FLIT (d = 128-bit FLIT, zero = NULL FLIT).
//
// FAULT (input): cube-side fault injection, one per run:
//    1 an orphan WR_RS with a tag no request carries (PK6)       2 first read response has DINV = 1 with ERRSTAT 0 (PK7)
//    3 an unsolicited ERROR response with TAG 0x55 (PK8)         4 first WR_RS is answered with MD_WR_RS (TX1)
//    5 the 5th response is dropped (TX2)                         6 first read response data is wrong (TX3)
//    7 first atomic response has the atomic flag flipped (TX4)   8 first write response carries ERRSTAT 0x7F (TX6)
//    9 the vault reported for the first request is wrong (TX7)  13 LxTXPS follows LxRXPS 4 us late (PW1)
//   14 the cube keeps sending 1200 clocks after LxTXPS fell (PW6) 15 PRBS 100 us after LxTXPS rose (PW8)
//   16 the cube sends PRBS in down mode, while LxRXPS is low after P_RST_N rose (PS3)
// parameter LFAULT: link-layer fault (hmc_link.sv FAULT).
`timescale 1ps/1ps

module hmc_cube #(
  parameter integer CUBE_ID  = 1,
  parameter integer DENS     = 0,       // 0: 4 GB (3 bank bits), 1: 8 GB (4 bank bits)
  parameter integer BLOCK    = 1,       // maximum block size 0..3 = 32, 64, 128, 256 bytes (default register value 64 B)
  parameter integer LATENCY  = 12,
  parameter integer RXTOK    = 128,
  parameter integer IRTX     = 6,
  parameter integer IRRX     = 3,
  parameter integer LAG_NULL = 50,      // clocks after the host's first NULL FLIT
  parameter integer LAG_TS1  = 10,      // clocks after the host's TS1
  parameter integer LAG_NULL2 = 20,     // clocks after the host's NULL FLITs that follow TS1 (tRESP3: 10 ns .. 200 ns)
  parameter integer PRBSN    = 50,
  parameter integer CLK_PS   = 640,
  parameter integer TPST_CLK = 100,     // LxRXPS to LxTXPS (clocks)
  parameter integer REV      = 2,      // protocol revision: 2 = HMC 2.1 field layout, 1 = revision 1.1 (openHMC layout)
  parameter integer LFAULT   = 0
) (
  input  logic         clk,
  input  logic         rst_n,
  input  logic [7:0]   fault,
  input  logic [1:0]   rx_k,
  input  logic [127:0] rx_d,
  output logic [1:0]   tx_k,
  output logic [127:0] tx_d,
  input  logic         rxps,
  output logic         txps,
  output logic         obs_v,
  output logic [4:0]   obs_vault,
  output logic [3:0]   obs_bank,
  output logic         link_failed
);
  // ---------------------------------------------------------------- training / power
  integer st, cnt, tcnt;
  logic   seen_null, seen_ts1;
  logic   restart;
  logic   active;
  logic   txps_r;
  integer rxps_d, txps_wait, sleep_cnt, wake_cnt;
  logic   rxps_q;

  wire [127:0] l_tx_d;
  wire         l_tx_v;
  wire         l_ur_v, l_ur_first, l_ur_last, l_ur_good;
  wire [127:0] l_ur_d;
  logic        uq_wr;
  logic [127:0] uq_d;
  wire [31:0]  n_retry;
  wire         err_abort;
  logic        rel_v;
  logic [4:0]  rel_n;

  hmc_link #(.RXTOK(RXTOK), .IRTX(IRTX), .IRRX(IRRX), .NULLHOLD(32), .REV(REV), .FAULT(LFAULT)) link (
    .clk(clk), .rst_n(rst_n), .hold(!active), .restart(restart), .rx_d(rx_d), .rx_v(active && rx_k == 2'd3),
    .tx_d(l_tx_d), .tx_v(l_tx_v), .uq_wr(uq_wr), .uq_d(uq_d),
    .ur_v(l_ur_v), .ur_d(l_ur_d), .ur_first(l_ur_first), .ur_last(l_ur_last), .ur_good(l_ur_good),
    .rel_v(rel_v), .rel_n(rel_n), .failed(link_failed), .err_abort(err_abort), .n_retry(n_retry));

  // states: 0 idle (waiting for the host), 1 PRBS, 2 wait for the host's NULL, 3 NULL, 4 wait for TS1, 5 TS1, 6 wait for NULL after TS1, 7 NULL after TS1 then active, 8 sleep
  logic [1:0] o_k;
  logic [127:0] o_d;
  logic        late_prbs;
  integer      txps_dly, stop_cnt;
  integer      pclk, pq_w, pq_r;
  integer      pq_t [0:7];
  reg          pq_v [0:7];
  always @(posedge clk) begin
    restart <= 1'b0;
    if (!rst_n) begin
      st <= 0; cnt <= 0; seen_null <= 1'b0; seen_ts1 <= 1'b0; active <= 1'b0; o_k <= 2'd0; txps_r <= 1'b1; rxps_q <= 1'b1; txps_dly <= 0; pclk <= 0; pq_w <= 0; pq_r <= 0; stop_cnt <= 0; late_prbs <= 1'b0;
    end else begin
      rxps_q <= rxps;
      // LxTXPS reproduces EVERY transition of LxRXPS after TPST (fault 13: 4 us late); a queue of (due clock, value) so that a pulse shorter than TPST
      // (an invalid retraining pulse, PW4 stimulus) is still followed edge by edge instead of being swallowed
      pclk <= pclk + 1;
      if (rxps != rxps_q) begin
        pq_t[pq_w] <= pclk + ((fault == 8'd13) ? TPST_CLK + 6300 : TPST_CLK); pq_v[pq_w] <= rxps; pq_w <= (pq_w + 1) % 8;
      end
      if (pq_r != pq_w && pq_t[pq_r] == pclk) begin
        pq_r <= (pq_r + 1) % 8;
        txps_r <= pq_v[pq_r];
        if (!pq_v[pq_r]) begin st <= 8; active <= 1'b0; stop_cnt <= (fault == 8'd14) ? 1200 : 0; cnt <= 0; end
        else begin st <= 0; cnt <= (fault == 8'd15) ? 156250 : 0; end
      end
      case (st)
        0: begin o_k <= 2'd0; if (cnt > 0) cnt <= cnt - 1; else if ((rxps && txps_r && rx_k != 2'd0) || (fault == 8'd16 && !rxps)) begin st <= 1; cnt <= PRBSN; end end
        1: begin o_k <= 2'd1; if (cnt > 0) cnt <= cnt - 1; else st <= 2; end
        2: begin o_k <= 2'd1; if (rx_k == 2'd3) begin st <= 3; cnt <= LAG_NULL; end end
        3: begin o_k <= (cnt > 0) ? 2'd1 : 2'd3; if (cnt > 0) cnt <= cnt - 1; else st <= 4; end
        4: begin o_k <= 2'd3; if (rx_k == 2'd2) begin st <= 5; cnt <= LAG_TS1; end end
        5: begin o_k <= (cnt > 0) ? 2'd3 : 2'd2; if (cnt > 0) cnt <= cnt - 1; else st <= 6; end
        6: begin o_k <= 2'd2; if (rx_k == 2'd3) begin st <= 7; cnt <= LAG_NULL2; end end
        7: begin
          o_k <= (cnt > 0) ? 2'd2 : 2'd3;
          if (cnt > 0) cnt <= cnt - 1; else begin st <= 9; active <= 1'b1; restart <= 1'b1; end
        end
        9: o_k <= 2'd3;
        8: begin o_k <= (stop_cnt > 0) ? 2'd3 : 2'd0; if (stop_cnt > 0) stop_cnt <= stop_cnt - 1; end
        default: o_k <= 2'd0;
      endcase
    end
  end
  assign txps = txps_r;
  assign tx_k = o_k;
  assign tx_d = (o_k == 2'd3 && st == 9) ? l_tx_d : 128'd0;

  // ---------------------------------------------------------------- memory (content addressable, 16-byte blocks)
  localparam integer NM = 2048;
  reg [29:0]  m_a [0:NM-1];
  reg [127:0] m_d [0:NM-1];
  reg         m_p [0:NM-1];
  integer     m_n;
  reg [31:0] r_scratch;
  reg [31:0] r_cfg;

  function automatic integer mfind(input [29:0] a);
    integer j;
    begin
      mfind = -1;
      for (j = 0; j < m_n; j = j + 1) if (m_a[j] == a) mfind = j;
    end
  endfunction

  // ---------------------------------------------------------------- request execution
  reg [127:0] rp [0:16];                // request packet
  integer     rn;
  reg [127:0] pw [0:16];                // response under construction
  // response queue: 32 entries x up to 17 FLITs
  reg [127:0] q_w [0:543];
  integer     q_n [0:31];
  integer     q_t [0:31];
  reg         q_v [0:31];
  integer     q_c [0:31];
  integer     cyc, nresp, nreq, mode_busy;
  integer     send_q, send_i;

  integer b_bytes, vl, bl, bb;
  function automatic integer vault_of(input [33:0] a);
    begin vault_of = (a >> vl) & 31; end
  endfunction
  function automatic integer bank_of(input [33:0] a);
    begin bank_of = (a >> bl) & ((1 << bb) - 1); end
  endfunction

  // block address (ADRS[33:4]) of the i-th 16-byte block of an access, with wrap inside the maximum block
  function automatic [29:0] blk_of(input [33:0] a, input integer i);
    reg [33:0] base, off;
    begin
      base = a & ~(b_bytes - 1);
      off = ((a & (b_bytes - 1) & ~34'd15) + 16 * i) & (b_bytes - 1);
      blk_of = (base | off) >> 4;
    end
  endfunction

  task automatic put_block(input [29:0] a, input [127:0] d);
    integer j;
    begin
      j = mfind(a);
      if (j < 0) begin j = m_n; m_n = m_n + 1; m_a[j] = a; end
      m_d[j] = d; m_p[j] = 1'b0;
    end
  endtask
  task automatic poison_block(input [29:0] a);
    integer j;
    begin
      j = mfind(a);
      if (j < 0) begin j = m_n; m_n = m_n + 1; m_a[j] = a; end
      m_d[j] = 128'd0; m_p[j] = 1'b1;
    end
  endtask

  reg [127:0] mb;
  reg         mp;
  task automatic get_block(input [29:0] a);
    integer j;
    begin
      j = mfind(a);
      if (j < 0) begin mb = 128'd0; mp = 1'b0; end else begin mb = m_d[j]; mp = m_p[j]; end
    end
  endtask

  // response construction ---------------------------------------------------
  integer rsp_cmd, rsp_lng, rsp_tag, rsp_err, rsp_vault;
  reg orph_done = 1'b0;      // faults 1 and 3 inject once, at the 20th request
  reg     rsp_af, rsp_dinv, rsp_atomic, flt_done;
  reg [127:0] rdat [0:15];
  integer rdat_n;
  task automatic push_response;
    integer j, slot, n;
    reg [63:0] hdr, tl;
    reg [31:0] c;
    reg [127:0] ff;
    begin
      nresp = nresp + 1;
      // response-level faults (applied before the CRC is generated)
      if (fault == 8'd2 && rsp_cmd == 7'h38 && rsp_err == 0 && !flt_done && !rsp_atomic) begin rsp_dinv = 1'b1; flt_done = 1'b1; end
      if (fault == 8'd4 && rsp_cmd == 7'h39 && !flt_done) begin rsp_cmd = 7'h3B; flt_done = 1'b1; end
      if (fault == 8'd6 && rsp_cmd == 7'h38 && rdat_n > 0 && !rsp_atomic && rsp_err == 0 && !flt_done) begin rdat[0][5] = ~rdat[0][5]; flt_done = 1'b1; end
      if (fault == 8'd7 && rsp_atomic && !flt_done) begin rsp_af = ~rsp_af; flt_done = 1'b1; end
      if (fault == 8'd8 && rsp_cmd == 7'h39 && rsp_err == 0 && !flt_done) begin rsp_err = 8'h7F; flt_done = 1'b1; end
      if (!(fault == 8'd5 && nresp == 5)) begin
        n = 1 + rdat_n;
        hdr = 64'd0;
        hdr[6:0] = rsp_cmd[6:0]; hdr[33] = rsp_af; hdr[63:61] = CUBE_ID[2:0];
        tl = 64'd0;
        if (REV == 1) begin
          // revision 1.1 (openHMC): LNG[10:7], DLN[14:11], TAG[23:15], ERRSTAT[26:20]; no separate DINV (its 2.1 bit is inside ERRSTAT, so it is not driven)
          hdr[10:7] = n[3:0]; hdr[14:11] = n[3:0]; hdr[23:15] = rsp_tag[8:0];
          tl[26:20] = rsp_err[6:0];
        end else begin
          hdr[11:7] = n[4:0]; hdr[22:12] = rsp_tag[10:0];
          tl[28:22] = rsp_err[6:0]; tl[21] = rsp_dinv;
        end
        begin : pack
          reg [8*16*17-1:0] stream;
          integer bi;
          stream = 0;
          stream[63:0] = hdr;
          for (bi = 0; bi < rdat_n; bi = bi + 1) stream[64 + 128*bi +: 128] = rdat[bi];
          stream[64 + 128*rdat_n +: 64] = tl;
          for (j = 0; j < n; j = j + 1) pw[j] = stream[128*j +: 128];
        end
        // CRC
        c = 32'd0;
        for (j = 0; j < n; j = j + 1) begin
          ff = pw[j];
          if (j == n - 1) ff[127:96] = 32'd0;
          c = hmc_crc(c, ff);
        end
        pw[n-1][127:96] = c;
        slot = -1;
        for (j = 0; j < 32; j = j + 1) if (slot < 0 && !q_v[j]) slot = j;
        if (slot >= 0) begin
          for (j = 0; j < n; j = j + 1) q_w[slot*17 + j] = pw[j];
          q_n[slot] = n; q_t[slot] = cyc + LATENCY + (rsp_vault % 4); q_v[slot] = 1'b1; q_c[slot] = rsp_cmd;
        end
      end
    end
  endtask

  function automatic [31:0] hmc_crc(input [31:0] c0, input [127:0] f);
    reg [31:0] c;
    integer i;
    begin
      c = c0;
      for (i = 0; i < 128; i = i + 1) begin
        if (c[31] ^ f[i]) c = {c[30:0], 1'b0} ^ 32'h741B8CD7; else c = {c[30:0], 1'b0};
      end
      hmc_crc = c;
    end
  endfunction

  // atomics ------------------------------------------------------------------
  reg [127:0] a_mem, a_new, a_ret;
  reg         a_af, a_wr;
  task automatic do_atomic(input [6:0] c, input [127:0] imm, input [33:0] adrs, input [127:0] memv);
    reg [63:0] o64, i64, h64;
    reg [127:0] s;
    reg [64:0] s65;
    reg [128:0] s129;
    integer half;
    begin
      a_new = memv; a_ret = memv; a_af = 1'b0; a_wr = 1'b1;
      half = adrs[3] ? 64 : 0;
      o64 = memv[half +: 64];
      case (c)
        7'h12, 7'h22: begin // 2ADD8 / P_2ADD8: signed 32-bit immediates
          a_new[63:0]   = memv[63:0]   + {{32{imm[31]}}, imm[31:0]};
          a_new[127:64] = memv[127:64] + {{32{imm[95]}}, imm[95:64]};
        end
        7'h13, 7'h23: a_new = memv + {{64{imm[63]}}, imm[63:0]};
        7'h52: begin
          s65 = {1'b0, memv[63:0]} + {1'b0, imm[63:0]}; a_new[63:0] = s65[63:0]; a_af = s65[64];
          s65 = {1'b0, memv[127:64]} + {1'b0, imm[127:64]}; a_new[127:64] = s65[63:0]; a_af = a_af | s65[64];
        end
        7'h53: begin s129 = {1'b0, memv} + {1'b0, imm}; a_new = s129[127:0]; a_af = s129[128]; end
        7'h50, 7'h54: begin
          s65 = {1'b0, o64} + 65'd1; a_new[half +: 64] = s65[63:0]; a_af = s65[64] && c == 7'h50;
        end
        7'h11, 7'h21, 7'h51: begin
          i64 = imm[63:0]; h64 = imm[127:64];
          a_new[half +: 64] = (o64 & h64) | (i64 & ~h64);
          if (c == 7'h51) begin a_af = (a_new[half +: 64] != o64); a_ret = {64'd0, o64}; end
        end
        7'h6A: begin a_new = imm; end
        7'h40: begin a_new = memv ^ imm; a_af = (a_new != memv); end
        7'h41: begin a_new = memv | imm; a_af = (a_new != memv); end
        7'h42: begin a_new = ~(memv | imm); a_af = (a_new != memv); end
        7'h43: begin a_new = memv & imm; a_af = (a_new != memv); end
        7'h44: begin a_new = ~(memv & imm); a_af = (a_new != memv); end
        7'h60: begin a_wr = (imm[63:0] > o64); a_af = a_wr; if (a_wr) a_new[half +: 64] = imm[63:0]; a_ret = {64'd0, o64}; end
        7'h61: begin a_wr = (imm[63:0] < o64); a_af = a_wr; if (a_wr) a_new[half +: 64] = imm[63:0]; a_ret = {64'd0, o64}; end
        7'h62: begin a_wr = (imm > memv); a_af = a_wr; if (a_wr) a_new = imm; end
        7'h63: begin a_wr = (imm < memv); a_af = a_wr; if (a_wr) a_new = imm; end
        7'h64: begin a_wr = (imm[127:64] == o64); a_af = a_wr; if (a_wr) a_new[half +: 64] = imm[63:0]; a_ret = {64'd0, o64}; end
        7'h65: begin a_wr = (memv == 128'd0); a_af = a_wr; if (a_wr) a_new = imm; end
        7'h68: begin a_wr = 1'b0; a_af = (imm == memv); end
        7'h69: begin a_wr = 1'b0; a_af = (imm[63:0] == o64); end
        default: ;
      endcase
    end
  endtask

  // execute one request packet rp[0..rn-1]
  task automatic execute;
    reg [6:0] c;
    reg [33:0] adrs;
    reg [10:0] tag;
    reg [2:0] cub;
    integer lng, bytes, j, vlt, bnk, resp_kind, exp_lng, sz, rg, st_, szb;
    reg posted, atomic, ismode, valid, pois_tail, anypois;
    reg [29:0] ba;
    reg [127:0] imm;
    reg [31:0] mv;
    begin
      c = rp[0][6:0]; lng = (REV == 1) ? {1'b0, rp[0][10:7]} : rp[0][11:7]; tag = (REV == 1) ? {2'b00, rp[0][23:15]} : rp[0][22:12]; adrs = rp[0][57:24]; cub = rp[0][63:61];
      pois_tail = (REV == 1) ? 1'b0 : rp[rn-1][64+21];
      nreq = nreq + 1;
      b_bytes = 32 << r_cfg[1:0];
      vl = 5 + r_cfg[1:0];
      bl = vl + 5;
      bb = r_cfg[2] ? 4 : (DENS ? 4 : 3);
      vlt = vault_of(adrs); bnk = bank_of(adrs);
      obs_v <= 1'b1; obs_vault <= (fault == 8'd9 && nreq == 1) ? vlt[4:0] ^ 5'd1 : vlt[4:0]; obs_bank <= bnk[3:0];
      rsp_vault = vlt; rsp_tag = tag; rsp_af = 1'b0; rsp_dinv = 1'b0; rsp_err = 0; rdat_n = 0; rsp_atomic = 1'b0;
      // command class
      valid = 1'b1; posted = 1'b0; atomic = 1'b0; ismode = 1'b0; resp_kind = 1; exp_lng = 1; bytes = 0; // resp_kind 0 none, 1 WR_RS, 2 RD_RS, 3 MD_RD_RS, 4 MD_WR_RS
      case (c)
        7'h08: begin exp_lng = 2; bytes = 16; end 7'h09: begin exp_lng = 3; bytes = 32; end 7'h0A: begin exp_lng = 4; bytes = 48; end 7'h0B: begin exp_lng = 5; bytes = 64; end
        7'h0C: begin exp_lng = 6; bytes = 80; end 7'h0D: begin exp_lng = 7; bytes = 96; end 7'h0E: begin exp_lng = 8; bytes = 112; end 7'h0F: begin exp_lng = 9; bytes = 128; end
        7'h4F: begin exp_lng = 17; bytes = 256; end
        7'h18: begin exp_lng = 2; bytes = 16; posted = 1; end 7'h19: begin exp_lng = 3; bytes = 32; posted = 1; end 7'h1A: begin exp_lng = 4; bytes = 48; posted = 1; end
        7'h1B: begin exp_lng = 5; bytes = 64; posted = 1; end 7'h1C: begin exp_lng = 6; bytes = 80; posted = 1; end 7'h1D: begin exp_lng = 7; bytes = 96; posted = 1; end
        7'h1E: begin exp_lng = 8; bytes = 112; posted = 1; end 7'h1F: begin exp_lng = 9; bytes = 128; posted = 1; end 7'h5F: begin exp_lng = 17; bytes = 256; posted = 1; end
        7'h30: begin exp_lng = 1; bytes = 16; resp_kind = 2; end 7'h31: begin exp_lng = 1; bytes = 32; resp_kind = 2; end 7'h32: begin exp_lng = 1; bytes = 48; resp_kind = 2; end
        7'h33: begin exp_lng = 1; bytes = 64; resp_kind = 2; end 7'h34: begin exp_lng = 1; bytes = 80; resp_kind = 2; end 7'h35: begin exp_lng = 1; bytes = 96; resp_kind = 2; end
        7'h36: begin exp_lng = 1; bytes = 112; resp_kind = 2; end 7'h37: begin exp_lng = 1; bytes = 128; resp_kind = 2; end 7'h77: begin exp_lng = 1; bytes = 256; resp_kind = 2; end
        7'h10: begin exp_lng = 2; ismode = 1; resp_kind = 4; end
        7'h28: begin exp_lng = 1; ismode = 1; resp_kind = 3; end
        7'h12, 7'h13, 7'h11, 7'h40, 7'h41, 7'h42, 7'h43, 7'h44, 7'h60, 7'h61, 7'h62, 7'h63, 7'h64, 7'h65, 7'h68, 7'h69, 7'h51, 7'h52, 7'h53, 7'h6A: begin
          exp_lng = 2; atomic = 1;
          resp_kind = (c == 7'h12 || c == 7'h13 || c == 7'h11 || c == 7'h68 || c == 7'h69) ? 1 : 2;
        end
        7'h22, 7'h23, 7'h21: begin exp_lng = 2; atomic = 1; posted = 1; end
        7'h50: begin exp_lng = 1; atomic = 1; resp_kind = 1; end
        7'h54: begin exp_lng = 1; atomic = 1; posted = 1; end
        default: valid = 1'b0;
      endcase
      if (posted) resp_kind = 0;
      if (!valid) begin
        rsp_cmd = 7'h39; rsp_err = 8'h30; rdat_n = 0; push_response;
      end else if (lng != exp_lng || rn != exp_lng) begin
        rsp_cmd = 7'h39; rsp_err = 8'h31; rdat_n = 0; push_response;
      end else if (cub != CUBE_ID) begin
        rsp_cmd = 7'h39; rsp_err = 8'h32; rdat_n = 0; push_response;
      end else if (ismode) begin
        if (mode_busy != 0) begin
          rsp_cmd = 7'h3E; rsp_tag = CUBE_ID; rsp_err = 8'h78; rdat_n = 0; push_response;
        end else begin
          mode_busy = 1;
          rg = adrs[21:0]; sz = adrs[26:22]; st_ = adrs[31:27]; szb = (sz == 0) ? 32 : sz;
          if (c == 7'h28) begin
            mv = 32'd0;
            if (rg == 1) mv = CUBE_ID; else if (rg == 2) mv = r_scratch; else if (rg == 3) mv = r_cfg; else if (rg == 4) mv = 32'h0000_0306; else if (rg == 5) mv = 32'd0;
            mv = mv >> st_;
            if (szb < 32) mv = mv & ((32'd1 << szb) - 1);
            rdat[0] = {96'd0, mv}; rdat_n = 1; rsp_cmd = 7'h3A; push_response;
          end else begin
            mv = rp[0][64 +: 32];
            if (rg == 2 || rg == 3) begin
              for (j = 0; j < 32; j = j + 1) if (j >= st_ && j < st_ + szb) begin
                if (rg == 2) r_scratch[j] = mv[j - st_]; else r_cfg[j] = mv[j - st_];
              end
            end
            rdat_n = 0; rsp_cmd = 7'h3B; push_response;
          end
        end
      end else if (atomic) begin
        ba = blk_of(adrs & ~34'd15, 0);
        get_block(ba);
        if (mp) begin
          if (posted) begin rsp_cmd = 7'h3E; rsp_tag = CUBE_ID; rsp_err = 8'h03; rdat_n = 0; push_response; end
          else begin
            rsp_err = 8'h03;
            if (resp_kind == 1) begin rsp_cmd = 7'h39; rdat_n = 0; end else begin rsp_cmd = 7'h38; rdat[0] = 128'd0; rdat_n = 1; end
            push_response;
          end
        end else begin
          imm = (rn > 1) ? rp[0][127:64] : 128'd0;
          // payload: the 16 data bytes follow the 8-byte header
          imm = {rp[1][63:0], rp[0][127:64]};
          rsp_atomic = 1'b1;
          do_atomic(c, imm, adrs, mb);
          if (a_wr) put_block(ba, a_new);
          if (!posted) begin
            rsp_af = a_af;
            if (resp_kind == 1) begin rsp_cmd = 7'h39; rdat_n = 0; end else begin rsp_cmd = 7'h38; rdat[0] = a_ret; rdat_n = 1; end
            push_response;
          end
        end
      end else if (resp_kind == 2) begin
        anypois = 1'b0;
        for (j = 0; j < bytes / 16; j = j + 1) begin
          get_block(blk_of(adrs, j)); rdat[j] = mb; anypois = anypois | mp;
        end
        rdat_n = bytes / 16; rsp_cmd = 7'h38; rsp_err = anypois ? 8'h03 : 8'h00;
        push_response;
      end else begin
        // writes: the data bytes follow the header: byte stream = {hdr[63:0], data..}
        begin : wr
          reg [8*16*17-1:0] stream;
          integer bi;
          stream = 0;
          for (bi = 0; bi < rn; bi = bi + 1) stream[128*bi +: 128] = rp[bi];
          for (j = 0; j < bytes / 16; j = j + 1) begin
            if (pois_tail && (j % 2 == 0)) poison_block(blk_of(adrs, j));
            else put_block(blk_of(adrs, j), stream[64 + 128*j +: 128]);
          end
        end
        if (!posted) begin rsp_cmd = 7'h39; rdat_n = 0; push_response; end
      end
    end
  endtask

  integer ci, cj, rcv_n;
  reg [127:0] cf [0:16];
  integer sq;
  integer first_resp;
  always @(posedge clk) begin
    obs_v <= 1'b0;
    rel_v <= 1'b0; rel_n <= 5'd0;
    uq_wr <= 1'b0; uq_d <= 128'd0;
    if (!rst_n) begin
      m_n = 0; flt_done = 1'b0; r_scratch = 32'd0; r_cfg = BLOCK | (DENS << 2); nresp = 0; nreq = 0; mode_busy = 0; cyc = 0; rcv_n = 0; send_q = -1; send_i = 0; first_resp = 1;
      for (ci = 0; ci < 32; ci = ci + 1) q_v[ci] = 1'b0;
    end else begin
      cyc = cyc + 1;
      // receive the request packet FLIT by FLIT
      if (l_ur_v) begin
        if (l_ur_first) rcv_n = 0;
        rp[rcv_n] = l_ur_d; rcv_n = rcv_n + 1;
        if (l_ur_last) begin
          rn = rcv_n;
          if (l_ur_good) begin
            rel_v <= 1'b1; rel_n <= rn[4:0];
            execute;
          end
          rcv_n = 0;
        end
      end
      // orphan WR_RS: a response whose tag no request carries (fault 1)
      if (fault == 8'd1 && nreq >= 20 && !orph_done) begin
        orph_done = 1'b1;
        rsp_cmd = 7'h39; rsp_tag = 11'h7F0; rsp_err = 8'h00; rdat_n = 0; rsp_vault = 0; rsp_af = 1'b0; rsp_dinv = 1'b0; push_response;
      end
      // unsolicited ERROR response (fault 3)
      if (fault == 8'd3 && nreq >= 20 && !orph_done) begin
        orph_done = 1'b1;
        rsp_cmd = 7'h3E; rsp_tag = 11'h055; rsp_err = 8'h7F; rdat_n = 0; rsp_vault = 0; rsp_af = 1'b0; rsp_dinv = 1'b0; push_response;
      end
      // send ready responses one FLIT per clock
      if (send_q < 0) begin
        sq = -1;
        for (ci = 0; ci < 32; ci = ci + 1) if (q_v[ci] && q_t[ci] <= cyc && (sq < 0 || q_t[ci] < q_t[sq])) sq = ci;
        if (sq >= 0) begin send_q = sq; send_i = 0; if (q_c[sq] == 7'h3A || q_c[sq] == 7'h3B) mode_busy = 0; end
      end
      if (send_q >= 0) begin
        uq_wr <= 1'b1; uq_d <= q_w[send_q*17 + send_i];
        send_i = send_i + 1;
        if (send_i == q_n[send_q]) begin q_v[send_q] = 1'b0; send_q = -1; end
      end
    end
  end
endmodule
