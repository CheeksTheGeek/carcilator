// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// usb4_ll_g4: the Gen 4 lane engine of the SystemVerilog reference link partner (usb4_ll_ref), written from the USB4 Specification 2.0 and not from the Rust model: Lane
// Initialization Phase 4 / 5 at Gen 4 (LFPS handshake, tPreData, Training Sequences TS1 .. TS4 with PRBS11 / PRTS7 bodies, SSC and the Counter of TS4), the Gen 4 coding of
// CL0 (7-trit Symbols, RS(504,480) over GF(2^11), blocks distributed Set by Set over two lanes, the De-skew Block, the PRTS19 / PRBS11 scrambler and the pre-coder) and
// the CL0s (RX) responder (CL_OFF seen, LFPS, CL0s_EXIT Phases 00t .. 10t, TS1 .. TS4).
//
// The lane interface is the one of README section 1: a line unit is a Set of 28 trits (kind 4), `d[55:0]` holds the trits, trit 0 (first on the wire) in bits 55:54
// (0t = 00b, 1t = 01b, 2t = 10b), `f` marks the first Set of a Training Sequence or of an RS-FEC block on that lane; kind 1 is an LFPS level, kind 0 electrical idle.
// `fault` (+FAULT of the partner): 11 four TS1 only (U4L-G7), 12 TS4 Counter 3 -> 5 (U4L-G8), 13 the TS4 Counter steps 500 ns after SSC activation (U4L-G9), 14 no De-skew Block (U4L-G10), 15 LFPS of 4
// cycles (U4L-I7), 16 tPreData of 300 ns (U4L-I8), 17 one wrong redundancy Symbol in a block (U4L-G11), 18 a lone control Symbol behind the CL0s_EXIT Ordered Sets (U4L-G12).
`timescale 1ps/1ps

module usb4_ll_g4 (
  input  wire         clk,
  input  wire         rst_n,
  input  wire [63:0]  now,
  input  wire [15:0]  tick,
  input  wire         start,         // Phase 5: the transmitters start (LFPS handshake)
  input  wire         flows_done,    // the TxFFE flows of both lanes completed (TS2 Indication 4h may be sent)
  input  wire [7:0]   fault,
  input  wire [2:0]   a_k0, a_k1,
  input  wire [127:0] a_d0, a_d1,
  input  wire         a_f0, a_f1,
  output reg  [2:0]   g_k0, g_k1,
  output reg  [127:0] g_d0, g_d1,
  output reg          g_f0, g_f1,
  output reg          g_ssc,
  output reg          cl0,           // both lanes are in CL0
  output reg          running,       // the engine drives the lanes
  output integer      n_exits,       // completed CL0s exits (responder)
  output integer      n_blocks       // RS-FEC blocks received
);
  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  // Symbol coding (4.3.2.5, Tables 4-60 .. 4-63): `sym2t` gives the 7 trits of an 11-bit Symbol, the first trit in bits 13:12 (0t = 00b, 1t = 01b, 2t = 10b)
  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  reg [3:0] b3 [0:7];   // Table 4-61: 3 bits to 2 trits (first trit in bits 3:2)
  function automatic [13:0] sym2t(input [10:0] v);
    integer b, c, d, t6;
    reg [1:0] t0; reg [3:0] p1, p2, p3;
    begin
      b = v[8:6]; c = v[5:3]; d = v[2:0];
      if (v[10:9] != 2'd3) begin
        t0 = v[10:9]; p1 = b3[b]; p2 = b3[c]; p3 = b3[d];
      end else begin
        // Table 4-63: trit 6 and the position of the two trits 11t
        case (b) 0: t6 = 0; 1: t6 = 1; 2: t6 = 2; 3: t6 = 0; 4: t6 = 1; 5: t6 = 2; 6: t6 = 0; default: t6 = 2; endcase
        t0 = t6;
        if (b <= 2)      begin p1 = b3[c]; p2 = b3[d]; p3 = 4'b0101; end
        else if (b <= 5) begin p1 = b3[c]; p2 = 4'b0101; p3 = b3[d]; end
        else             begin p1 = 4'b0101; p2 = b3[c]; p3 = b3[d]; end
      end
      sym2t = {t0, p1, p2, p3};
    end
  endfunction

  reg [10:0] inv [0:16383];     // the 14-bit trit pattern to its Symbol, built from sym2t
  integer iv;
  initial begin
    b3[0] = 4'b0000; b3[1] = 4'b0001; b3[2] = 4'b0010; b3[3] = 4'b0100; b3[4] = 4'b0110; b3[5] = 4'b1000; b3[6] = 4'b1001; b3[7] = 4'b1010;
    for (iv = 0; iv < 16384; iv = iv + 1) inv[iv] = 11'h7FF;
    for (iv = 0; iv < 2048; iv = iv + 1) inv[sym2t(iv[10:0])] = iv[10:0];
  end

  // a control Symbol is given by its 7 trits as printed in App. F (trits 6:4 = 111t); its binary value is that of the Symbol whose trits 6:4 are 210t
  function automatic [10:0] ctl_bin(input [13:0] t);
    reg [13:0] u;
    begin
      u = t;
      if (t[13:8] == 6'b010101) u[13:8] = 6'b100100;
      ctl_bin = inv[u];
    end
  endfunction
  function automatic [13:0] ctl_t(input integer x3, input integer x2, input integer x1, input integer x0);
    ctl_t = {2'd1, 2'd1, 2'd1, x3[1:0], x2[1:0], x1[1:0], x0[1:0]};
  endfunction
  function automatic [13:0] t_deskew(input integer x);
    t_deskew = ctl_t(0, x / 9, (x / 3) % 3, x % 3);
  endfunction
  function automatic [13:0] t_cl0s(input integer p);   // CL0s Phase 00t, 01t, 02t, 10t (Table 4-64)
    t_cl0s = ctl_t(2, 0, (p == 3) ? 1 : 0, (p == 3) ? 0 : p);
  endfunction
  function automatic [13:0] t_cloff(input integer st, input integer ix);
    t_cloff = ctl_t(2, st, ix / 3, ix % 3);
  endfunction

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  // GF(2^11), p(x) = x^11 + x^2 + 1, RS(504,480): g(x) = prod (x - alpha^k), k = 0 .. 23, systematic (4.3.2.3)
  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  reg [10:0] gexp [0:4095];
  reg [10:0] glog [0:2047];
  reg [10:0] gen [0:24];
  integer gi, gj;
  reg [11:0] gx;
  function automatic [10:0] gmul(input [10:0] a, input [10:0] b);
    integer s;
    begin
      if (a == 11'd0 || b == 11'd0) gmul = 11'd0;
      else begin s = glog[a] + glog[b]; gmul = gexp[s]; end
    end
  endfunction
  initial begin
    gx = 12'd1;
    for (gi = 0; gi < 2047; gi = gi + 1) begin
      gexp[gi] = gx[10:0]; glog[gx[10:0]] = gi[10:0];
      gx = {gx[10:0], 1'b0};
      if (gx[11]) gx = (gx ^ 12'h805) & 12'h7FF;
    end
    for (gi = 2047; gi < 4096; gi = gi + 1) gexp[gi] = gexp[gi - 2047];
    for (gi = 0; gi <= 24; gi = gi + 1) gen[gi] = 11'd0;
    gen[0] = 11'd1;
    for (gi = 0; gi < 24; gi = gi + 1)
      for (gj = gi + 1; gj >= 1; gj = gj - 1) gen[gj] = gen[gj] ^ gmul(gen[gj - 1], gexp[gi]);
  end

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  // Blocks: 480 payload Symbols + 24 redundancy Symbols = 126 Sets; Set j goes to lane j mod 2 (4.3.2.4)
  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  reg [10:0] idle_sym [0:479];          // the Idle Packet stream 08 01 00 11 ... as 11-bit Symbols, MSB first
  reg [55:0] blk [0:125];
  reg [10:0] msg [0:479];
  reg [10:0] par [0:23];
  reg [13:0] tr [0:503];
  integer bi, bj, bk, bb;
  reg [10:0] fb;
  reg [13:0] xt;
  reg [7:0]  stream_byte;
  initial begin
    for (bi = 0; bi < 480; bi = bi + 1) begin
      idle_sym[bi] = 11'd0;
      for (bj = 0; bj < 11; bj = bj + 1) begin
        bb = 11 * bi + bj;
        case ((bb / 8) % 4) 0: stream_byte = 8'h08; 1: stream_byte = 8'h01; 2: stream_byte = 8'h00; default: stream_byte = 8'h11; endcase
        idle_sym[bi][10 - bj] = stream_byte[7 - (bb % 8)];
      end
    end
  end
  // kind 0: idle data, 1: the De-skew Block (Table 4-70), 2: idle data behind os_n CL0s_EXIT Ordered Sets of Phase os_p; `defect` 17 / 18: see the header
  reg [55:0] tbl [0:9*126-1];   // blocks: 0 idle, 1 De-skew, 2 .. 5 CL0s_EXIT Phase 00t .. 10t, 6 idle with a wrong redundancy Symbol, 7 Phase 00t with a data Symbol in it
  integer tb_i, tb_j;
  task automatic make_block(input integer kind, input integer os_n, input integer os_p, input integer defect);
    begin
      for (bi = 0; bi < 480; bi = bi + 1) begin msg[bi] = idle_sym[bi]; tr[bi] = sym2t(idle_sym[bi]); end
      if (kind == 1) begin
        for (bi = 0; bi < 120; bi = bi + 1) begin
          xt = t_deskew((bi < 36) ? (bi / 2) : 17);
          for (bk = 0; bk < 4; bk = bk + 1) begin msg[4 * bi + bk] = ctl_bin(xt); tr[4 * bi + bk] = xt; end
        end
      end else if (kind == 2) begin
        for (bi = 0; bi < os_n; bi = bi + 1) begin
          xt = t_cl0s(os_p);
          for (bk = 0; bk < 4; bk = bk + 1) begin msg[4 * bi + bk] = ctl_bin(xt); tr[4 * bi + bk] = xt; end
        end
      end
      // defect 18: a lone control Symbol (DESKEW.3) in the data behind the Ordered Sets: not a Set of four identical control Symbols
      if (defect == 18) begin xt = t_deskew(3); msg[121] = ctl_bin(xt); tr[121] = xt; end
      for (bi = 0; bi < 24; bi = bi + 1) par[bi] = 11'd0;
      for (bi = 0; bi < 480; bi = bi + 1) begin
        fb = msg[bi] ^ par[0];
        for (bj = 0; bj < 23; bj = bj + 1) par[bj] = par[bj + 1] ^ gmul(fb, gen[bj + 1]);
        par[23] = gmul(fb, gen[24]);
      end
      if (defect == 17) par[3] = par[3] ^ 11'h001;
      for (bi = 0; bi < 24; bi = bi + 1) tr[480 + bi] = sym2t(par[bi]);
      for (bi = 0; bi < 126; bi = bi + 1) blk[bi] = {tr[4 * bi], tr[4 * bi + 1], tr[4 * bi + 2], tr[4 * bi + 3]};
    end
  endtask

  reg tbl_ready;
  initial tbl_ready = 1'b0;
  task automatic build_tables;
    begin
    make_block(0, 0, 0, 0);  for (tb_j = 0; tb_j < 126; tb_j = tb_j + 1) tbl[0 * 126 + tb_j] = blk[tb_j];
    make_block(1, 0, 0, 0);  for (tb_j = 0; tb_j < 126; tb_j = tb_j + 1) tbl[1 * 126 + tb_j] = blk[tb_j];
    for (tb_i = 0; tb_i < 4; tb_i = tb_i + 1) begin
      make_block(2, 24, tb_i, 0); for (tb_j = 0; tb_j < 126; tb_j = tb_j + 1) tbl[(2 + tb_i) * 126 + tb_j] = blk[tb_j];
    end
    make_block(0, 0, 0, 17); for (tb_j = 0; tb_j < 126; tb_j = tb_j + 1) tbl[6 * 126 + tb_j] = blk[tb_j];
    make_block(2, 24, 0, 18); for (tb_j = 0; tb_j < 126; tb_j = tb_j + 1) tbl[7 * 126 + tb_j] = blk[tb_j];
    tbl_ready = 1'b1;
    end
  endtask

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  // Pseudo-random sequences (Table 4-66): PRBS11 a[n] = a[n-9] ^ a[n-11]; PRTS7 / PRTS19 a[n] = a[n-2] + 2 a[n-N] (mod 3). The seed values are produced first.
  // State: PRBS11 `h` bit i = h[i] (h[0] oldest); PRTS `h` trit j in bits 2j+1:2j.
  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  function automatic [10:0] prbs_seed(input integer tx);
    begin
      case (tx)
        0: prbs_seed = 11'b11111111111;
        1: prbs_seed = 11'b00001110111;     // "11101110000": h[0] = 1, h[1] = 1, h[2] = 1, h[3] = 0, h[4] = 1, h[5] = 1, h[6] = 1, h[7..10] = 0
        default: prbs_seed = 11'b00001111011; // "11011110000"
      endcase
    end
  endfunction
  function automatic [13:0] prts7_seed(input integer tx);
    begin
      case (tx)   // "1111111", "0120210", "1210212": character j is trit h[j]
        0: prts7_seed = {2'd1,2'd1,2'd1,2'd1,2'd1,2'd1,2'd1};
        1: prts7_seed = {2'd0,2'd1,2'd2,2'd0,2'd2,2'd1,2'd0};   // h[6] .. h[0] = 0 1 2 0 2 1 0 reversed order below
        default: prts7_seed = {2'd2,2'd1,2'd2,2'd0,2'd1,2'd2,2'd1};
      endcase
    end
  endfunction
  // PRTS seed strings are loaded character by character so that the first character is h[0]
  function automatic [13:0] load7(input integer tx);
    reg [13:0] h; integer q; reg [55:0] s;
    begin
      // strings as digits, first character first
      case (tx)
        0: s = 56'h01_01_01_01_01_01_01;
        1: s = 56'h00_01_02_00_02_01_00;
        default: s = 56'h01_02_01_00_01_02_02;   // "1210212" would be 1 2 1 0 2 1 2, fixed below
      endcase
      if (tx == 2) s = 56'h01_02_01_00_02_01_02;
      for (q = 0; q < 7; q = q + 1) h[2*q +: 2] = s[8 * (6 - q) +: 2];
      load7 = h;
    end
  endfunction
  function automatic [37:0] load19(input integer tx);
    reg [37:0] h; integer q;
    reg [151:0] s;
    begin
      // "1111111111111111111", "1210120212021012101", "1210121020102120212"
      case (tx)
        0: s = {19{8'h01}};
        1: s = {8'h01,8'h02,8'h01,8'h00,8'h01,8'h02,8'h00,8'h02,8'h01,8'h02,8'h00,8'h02,8'h01,8'h00,8'h01,8'h02,8'h01,8'h00,8'h01};
        default: s = {8'h01,8'h02,8'h01,8'h00,8'h01,8'h02,8'h01,8'h00,8'h02,8'h00,8'h01,8'h00,8'h02,8'h01,8'h02,8'h00,8'h02,8'h01,8'h02};
      endcase
      for (q = 0; q < 19; q = q + 1) h[2*q +: 2] = s[8 * (18 - q) +: 2];
      load19 = h;
    end
  endfunction
  function automatic [11:0] prbs_next(input [10:0] h);   // {output bit, next state}
    prbs_next = {h[0], (h[2] ^ h[0]), h[10:1]};
  endfunction
  function automatic [15:0] prts7_next(input [13:0] h);  // {output trit (2 bits), next state}
    reg [1:0] v;
    begin
      v = (h[11:10] + 2 * h[1:0]) % 3;
      prts7_next = {h[1:0], v, h[13:2]};
    end
  endfunction
  function automatic [39:0] prts19_next(input [37:0] h);
    reg [1:0] v;
    begin
      v = (h[35:34] + 2 * h[1:0]) % 3;
      prts19_next = {h[1:0], v, h[37:2]};
    end
  endfunction

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  // lane state
  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  reg [10:0] tsb [0:1];       // TS1 body generator per transmitter
  reg [13:0] ts7 [0:1];       // TS2 .. TS4 body generator
  reg [37:0] sc19 [0:1];      // scrambler PRTS19 per lane
  reg [10:0] scb [0:1];       // scrambler PRBS11 per lane
  reg [1:0]  pcl [0:1];       // pre-coder state per lane
  reg [37:0] rc19 [0:1];      // descrambler (receive)
  reg [10:0] rcb [0:1];
  reg [1:0]  rpl [0:1];
  reg        scr_on;
  reg [1:0]  rscr_l;                     // per lane: the receive descrambler runs
  integer    pend_act [0:1];             // Sets of a TS4 with Counter Fh still to come on that lane

  // transmit
  integer st;                 // 0 idle, 1 LFPS, 2 tPreData, 3 TS, 4 CL0
  integer sub;                // 0 TS1, 1 TS2, 2 TS3, 3 TS4
  integer ind, sent_ind, tk;  // Indication, TS sent with it, Set index inside the TS (0 .. 15)
  integer ts_ctr, ts4_started;
  reg [63:0] t_ts4, t_ssc, t_pre, t_lfps_cyc;
  integer lfps_ticks, lfps_tx, lfps_rx, at_detect;
  reg     lfps_prev;
  integer half;
  integer set_n, blk_kind, os_pend, os_ph;
  integer l, q, pos;
  reg [55:0] w;
  reg [13:0] hdr_t;
  reg [27:0] hdr;
  reg [1:0]  tv;
  reg [11:0] r12; reg [15:0] r16; reg [39:0] r40;
  reg [1:0]  m, o;
  reg        ts_last;
  integer    need;

  // receive
  reg        rx_on;
  reg [1:0]  seen_any;                   // per lane: a TS header seen
  reg [1:0]  s_ts1_2, s_ts2, s_ts2_4, s_ts3, s_ts3_6, s_ts4, s_ts4_15;
  reg        rx_off;                      // CL0s (RX): receivers off after A's CL_OFF
  integer    x0s;                         // responder: 0 none, 1 LFPS, 2 wait receivers, 3 training
  reg [63:0] t_x0s_lfps, t_x0s_on;
  integer    cl_off_seen;
  reg [55:0] cloff1, cloff2;

  task automatic hdr_decode(input [55:0] d, output integer kind, output integer val);
    // kind 0 TS1 .. 3 TS4, -1 invalid; val = Indication / Counter
    integer p; reg [27:0] b; reg bad;
    begin
      bad = 1'b0;
      for (p = 0; p < 28; p = p + 1) begin
        case (d[55 - 2 * p -: 2]) 2'd2: b[27 - p] = 1'b1; 2'd0: b[27 - p] = 1'b0; default: begin b[27 - p] = 1'b0; bad = 1'b1; end endcase
      end
      kind = -1; val = 0;
      if (!bad && b[27:16] == 12'h7E0) begin
        if (b[15:8] == 8'hF0 && b[7:4] == ~b[3:0]) begin kind = 3; val = b[7:4]; end
        else if (b[7:0] == 8'h0F && b[15:12] == ~b[11:8]) begin
          case (b[15:12]) 4'd1, 4'd2: kind = 0; 4'd3, 4'd4: kind = 1; 4'd5, 4'd6: kind = 2; default: kind = -1; endcase
          val = b[15:12];
        end
      end
    end
  endtask

  // one Set of a Training Sequence for lane `lane`: Set index tk, kind `kd`, `v` Indication / Counter; the generators advance by 28 positions
  task automatic ts_set(input integer lane, input integer kd, input integer v, input integer tki, output [55:0] ow);
    integer p; reg [1:0] tt; reg [11:0] rb; reg [15:0] r7;
    begin
      hdr = 28'd0;
      hdr[27:16] = 12'h7E0;
      if (kd == 3) begin hdr[15:8] = 8'hF0; hdr[7:4] = v[3:0]; hdr[3:0] = ~v[3:0]; end
      else begin hdr[15:12] = v[3:0]; hdr[11:8] = ~v[3:0]; hdr[7:0] = 8'h0F; end
      for (p = 0; p < 28; p = p + 1) begin
        if (kd == 0) begin rb = prbs_next(tsb[lane]); tsb[lane] = rb[10:0]; tt = rb[11] ? 2'd2 : 2'd0; end
        else begin r7 = prts7_next(ts7[lane]); ts7[lane] = r7[13:0]; tt = r7[15:14]; end
        if (tki == 0) tt = hdr[27 - p] ? 2'd2 : 2'd0;
        ow[55 - 2 * p -: 2] = tt;
      end
    end
  endtask

  // the Set `src` of a CL0 block, scrambled and pre-coded by lane `lane` (4.3.2.7, 4.3.2.8)
  task automatic scr_set(input integer lane, input [55:0] src, input integer on, output [55:0] ow);
    integer p; reg [1:0] a, t, mm, oo; reg bq;
    reg [11:0] rb; reg [39:0] r19;
    begin
      for (p = 0; p < 28; p = p + 1) begin
        t = src[55 - 2 * p -: 2];
        if (on) begin
          r19 = prts19_next(sc19[lane]); sc19[lane] = r19[37:0]; a = r19[39:38];
          rb = prbs_next(scb[lane]); scb[lane] = rb[10:0]; bq = rb[11];
          mm = bq ? a : (2'd2 - a);
          t = (t + mm) % 3;
          oo = (t + 3 - pcl[lane]) % 3; pcl[lane] = oo; t = oo;
        end
        ow[55 - 2 * p -: 2] = t;
      end
    end
  endtask
  task automatic dscr_set(input integer lane, input [55:0] src, output [55:0] ow);
    integer p; reg [1:0] a, t, mm, x; reg bq;
    reg [11:0] rb; reg [39:0] r19;
    begin
      for (p = 0; p < 28; p = p + 1) begin
        x = src[55 - 2 * p -: 2];
        t = (x + rpl[lane]) % 3; rpl[lane] = x;
        r19 = prts19_next(rc19[lane]); rc19[lane] = r19[37:0]; a = r19[39:38];
        rb = prbs_next(rcb[lane]); rcb[lane] = rb[10:0]; bq = rb[11];
        mm = bq ? a : (2'd2 - a);
        t = (t + 3 - mm) % 3;
        ow[55 - 2 * p -: 2] = t;
      end
    end
  endtask

  task automatic start_scr;
    begin
      for (q = 0; q < 2; q = q + 1) begin sc19[q] = load19(q); scb[q] = prbs_seed(q); pcl[q] = 2'd0; end
    end
  endtask
  task automatic start_rscr_lane(input integer lane);
    begin
      rc19[lane] = load19(lane); rcb[lane] = prbs_seed(lane); rpl[lane] = 2'd0; rscr_l[lane] = 1'b1;
    end
  endtask
  task automatic clr_seen;
    begin seen_any = 2'b00; s_ts1_2 = 2'b00; s_ts2 = 2'b00; s_ts2_4 = 2'b00; s_ts3 = 2'b00; s_ts3_6 = 2'b00; s_ts4 = 2'b00; s_ts4_15 = 2'b00; end
  endtask
  task automatic put_ei(input integer lane);
    begin
      if (lane == 0) begin g_k0 <= 3'd0; g_d0 <= 128'd0; g_f0 <= 1'b0; end
      else begin g_k1 <= 3'd0; g_d1 <= 128'd0; g_f1 <= 1'b0; end
    end
  endtask
  task automatic put_set(input integer lane, input [55:0] ow, input fl);
    begin
      if (lane == 0) begin g_k0 <= 3'd4; g_d0 <= {72'd0, ow}; g_f0 <= fl; end
      else begin g_k1 <= 3'd4; g_d1 <= {72'd0, ow}; g_f1 <= fl; end
    end
  endtask

  // one receive Set of lane `lane`
  reg [55:0] dw;
  integer rk, rv;
  task automatic rx_set(input integer lane, input [127:0] d, input fl);
    begin
      if (pend_act[lane] > 0) begin
        // the rest of the TS4 with Counter Fh: the descrambler starts with the first Set after it (4.2.1.3.2.2)
        pend_act[lane] = pend_act[lane] - 1;
        if (pend_act[lane] == 0) start_rscr_lane(lane);
      end else if (rscr_l[lane]) begin
        dscr_set(lane, d[55:0], dw);
        if (lane == 0 && (dw == cloff1 || dw == cloff2) && !rx_off) begin
          // CL_OFF with Index 0t on Lane 0: this Port's receivers go off (CL0s (RX) or CL1 / CL2 entry by the partner)
          rx_off = 1'b1; rscr_l = 2'b00; cl_off_seen = cl_off_seen + 1;
        end
        if (lane == 0 && fl) n_blocks = n_blocks + 1;
      end else if (rx_on && fl) begin
        hdr_decode(d[55:0], rk, rv);
        if (rk >= 0) begin
          seen_any[lane] = 1'b1;
          if (rk == 0 && rv == 2) s_ts1_2[lane] = 1'b1;
          if (rk == 1) begin s_ts2[lane] = 1'b1; if (rv == 4) s_ts2_4[lane] = 1'b1; end
          if (rk == 2) begin s_ts3[lane] = 1'b1; if (rv == 6) s_ts3_6[lane] = 1'b1; if (rv == 5) s_ts3_6[lane] = s_ts3_6[lane]; end
          if (rk == 3) begin s_ts4[lane] = 1'b1; if (rv == 15) begin s_ts4_15[lane] = 1'b1; pend_act[lane] = 15; end end
        end
      end
    end
  endtask
  // TS3 with Indication 5h seen on a lane (the CL0s exit)
  reg [1:0] s_ts3_5;

  initial begin
    cloff1 = {t_cloff(1, 0), t_cloff(1, 0), t_cloff(1, 0), t_cloff(1, 0)};
    cloff2 = {t_cloff(2, 0), t_cloff(2, 0), t_cloff(2, 0), t_cloff(2, 0)};
  end

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  // the lane clock
  // ------------------------------------------------------------------------------------------------------------------------------------------------------------
  integer det_tx, ssc_i, bsel, ind_new, adv;
  reg     sub_done;
  // one line unit of CL0: Set `set_n` of the block in force on both lanes, scrambled and pre-coded
  task automatic cl0_step;
    begin
      if (set_n == 0) begin
        if (os_pend) begin bsel = (fault == 8'd18 && os_ph == 0 && n_exits == 0) ? 7 : 2 + os_ph; os_pend = 0; end
        else bsel = (bsel == 1) ? 1 : ((fault == 8'd17 && n_blocks > 20) ? 6 : 0);
      end
      for (l = 0; l < 2; l = l + 1) begin
        scr_set(l, tbl[bsel * 126 + 2 * set_n + l], scr_on, w);
        put_set(l, w, set_n == 0);
      end
      if (set_n == 62) begin set_n = 0; if (bsel == 1) bsel = 0; end else set_n = set_n + 1;
    end
  endtask

  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      if (!tbl_ready) build_tables;
      st = 0; sub = 0; ind = 0; sent_ind = 0; tk = 0; ts_ctr = 0; ts4_started = 0; t_ts4 = 64'd0; t_ssc = 64'd0; t_pre = 64'd0; lfps_ticks = 0; lfps_tx = 0; lfps_rx = 0;
      det_tx = 0; lfps_prev = 1'b0; set_n = 0; blk_kind = 0; os_pend = 0; os_ph = 0; scr_on = 1'b0; rscr_l = 2'b00; pend_act[0] = 0; pend_act[1] = 0; rx_on = 1'b0; rx_off = 1'b0; x0s = 0; ssc_i = 0;
      cl0 <= 1'b0; running <= 1'b0; g_ssc <= 1'b0; n_exits = 0; n_blocks = 0; cl_off_seen = 0; ts_last = 1'b0; bsel = 0;
      t_x0s_lfps = 64'd0; t_x0s_on = 64'd0; s_ts3_5 = 2'b00; dw = 56'd0;
      clr_seen;
      g_k0 <= 3'd0; g_k1 <= 3'd0; g_d0 <= 128'd0; g_d1 <= 128'd0; g_f0 <= 1'b0; g_f1 <= 1'b0;
    end else begin
      half = (20000 + tick / 2) / tick;
      // ---------------- receive: LFPS on Lane 0, Training Sequences / blocks on both lanes ----------------
      if (a_k0 == 3'd1) begin
        if (a_d0[0] && !lfps_prev) begin lfps_rx = lfps_rx + 1; if (lfps_rx == 1) det_tx = lfps_tx; end
        lfps_prev = a_d0[0];
      end else lfps_prev = 1'b0;
      if (a_k0 == 3'd4) rx_set(0, a_d0, a_f0);
      if (a_k1 == 3'd4) rx_set(1, a_d1, a_f1);
      // TS3 with Indication 5h (the CL0s exit): rx_set keeps TS3 of any Indication in s_ts3
      if (rx_on && !rscr_l[0]) begin
        if (a_k0 == 3'd4 && a_f0) begin hdr_decode(a_d0[55:0], rk, rv); if (rk == 2 && rv == 5) s_ts3_5[0] = 1'b1; end
        if (a_k1 == 3'd4 && a_f1) begin hdr_decode(a_d1[55:0], rk, rv); if (rk == 2 && rv == 5) s_ts3_5[1] = 1'b1; end
      end
      // ---------------- CL0s (RX) responder ----------------
      if (rx_off && x0s == 0 && a_k0 == 3'd1 && st == 4) begin
        x0s = 1; os_pend = 1; os_ph = 0; t_x0s_lfps = now; rx_on = 1'b0;
      end
      if (x0s == 1 && a_k0 == 3'd1) t_x0s_lfps = now;
      if (x0s == 1 && a_k0 != 3'd1 && now > t_x0s_lfps + 64'd4400) begin x0s = 2; t_x0s_on = now + 64'd150000; end
      if (x0s == 2 && now >= t_x0s_on) begin x0s = 3; rx_on = 1'b1; clr_seen; s_ts3_5 = 2'b00; end
      if (x0s == 3) begin
        if (os_ph == 0 && !os_pend && s_ts1_2 == 2'b11) begin os_ph = 1; os_pend = 1; end
        else if (os_ph == 1 && !os_pend && s_ts2_4 == 2'b11) begin os_ph = 2; os_pend = 1; end
        else if (os_ph == 2 && !os_pend && s_ts3_5 == 2'b11) begin os_ph = 3; os_pend = 1; end
        else if (os_ph == 3 && !os_pend && s_ts4_15 == 2'b11) begin
          rx_off = 1'b0; x0s = 0; rx_on = 1'b0; n_exits = n_exits + 1;
        end
      end
      // ---------------- transmit ----------------
      case (st)
        0: begin
             put_ei(0); put_ei(1);
             if (start) begin st = 1; lfps_ticks = 0; lfps_tx = 0; running <= 1'b1; end
           end
        1: begin   // LFPS on Lane 0 until 16 cycles after the partner's LFPS was detected (4.1.2.4 step 4)
             put_ei(1);
             need = (fault == 8'd15) ? 4 : 16;
             if (lfps_rx >= 1 && lfps_tx >= det_tx + need && lfps_ticks % (2 * half) == 0) begin
               st = 2; t_pre = now + ((fault == 8'd16) ? 64'd300000 : 64'd100000); put_ei(0);
             end else begin
               g_k0 <= 3'd1; g_d0 <= {127'd0, ((lfps_ticks / half) % 2 == 0)}; g_f0 <= 1'b0;
               if (lfps_ticks % (2 * half) == 0) lfps_tx = lfps_tx + 1;
               lfps_ticks = lfps_ticks + 1;
             end
           end
        2: begin
             put_ei(0); put_ei(1);
             if (now >= t_pre) begin
               st = 3; sub = 0; ind = 0; sent_ind = 0; tk = 0; ts_last = 1'b0;
               for (q = 0; q < 2; q = q + 1) begin tsb[q] = prbs_seed(q); ts7[q] = load7(q); end
               rx_on = 1'b1; clr_seen;
             end
           end
        3: begin   // Training Sequences
             if (tk == 0) begin
               // sub-state decisions at the boundary of a Training Sequence (Table 4-34, Figure 4-12)
               sub_done = 1'b0;
               for (adv = 0; adv < 3 && !sub_done; adv = adv + 1) begin
                 case (sub)
                   0: ind_new = (seen_any == 2'b11) ? 2 : 1;
                   1: ind_new = flows_done ? 4 : 3;
                   2: ind_new = ((s_ts3 | s_ts4) == 2'b11) ? 6 : 5;
                   default: ind_new = 0;
                 endcase
                 if (ind_new != ind) begin ind = ind_new; sent_ind = 0; end
                 sub_done = 1'b1;
                 if (sub == 0 && ind == 2 && sent_ind >= ((fault == 8'd11) ? 4 : 16) && ((s_ts1_2 | s_ts2) == 2'b11)) begin
                   sub = 1; sent_ind = 0; ind = 0; sub_done = 1'b0; for (q = 0; q < 2; q = q + 1) ts7[q] = load7(q);
                 end else if (sub == 1 && ind == 4 && sent_ind >= 16 && ((s_ts2_4 | s_ts3 | s_ts4) == 2'b11)) begin
                   sub = 2; sent_ind = 0; ind = 0; sub_done = 1'b0;
                 end else if (sub == 2 && ind == 6 && sent_ind >= 16 && ((s_ts3_6 | s_ts4) == 2'b11)) begin
                   sub = 3; sent_ind = 0; ind = 0; ts_ctr = 0; ts4_started = 0; ssc_i = 0; sub_done = 1'b1;
                 end
               end
               if (sub == 3 && ts_last) begin
                 // TS4 with Counter Fh was sent: CL0 with the scrambler and the pre-coder from the next Set on (4.2.1.3.2.2)
                 st = 4; set_n = 0; bsel = (fault == 8'd14) ? 0 : 1;
                 start_scr; scr_on = 1'b1;
                 cl0 <= 1'b1;
                 cl0_step;
               end
             end
             if (st == 3) begin
               if (sub == 3 && tk == 0 && !ts4_started) begin ts4_started = 1; t_ts4 = now; end
               for (l = 0; l < 2; l = l + 1) begin
                 ts_set(l, sub, (sub == 3) ? ts_ctr : ind, tk, w);
                 put_set(l, w, tk == 0);
               end
               if (tk == 15) begin
                 tk = 0; sent_ind = sent_ind + 1;
                 if (sub == 3) begin
                   if (ts_ctr == 15) ts_last = 1'b1;
                   else if (ssc_i && now >= t_ssc + ((fault == 8'd13) ? 64'd500000 : 64'd3000000)) ts_ctr = (fault == 8'd12 && ts_ctr == 3) ? 5 : ts_ctr + 1;
                 end
               end else tk = tk + 1;
               if (sub == 3 && ts4_started && !ssc_i && now >= t_ts4 + 64'd2000000) begin ssc_i = 1; g_ssc <= 1'b1; t_ssc = now; end
             end
           end
        4: cl0_step;
        default: begin put_ei(0); put_ei(1); end
      endcase
    end
  end
endmodule
