// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Independent SystemVerilog reference of the PHY-facing side of the OpenCAPI data link layer (DL 2.0 sections 2.8 lane multiplexing, 10 encoding and scrambling; PHY25 /
// PHY32 Table 4-1 lane skew), written from the specification text and Figure 10-1, not derived from crates/opencapi/src/phy.rs. x8 full width only.
//
// Both modules are combinational towards the pins (the pins of a cycle are a function of the DLX register and a few state registers, state advances on cclk), so the lane
// layer adds no latency: the beat the DLX registers on a slot edge is on the lanes in the four cycles that start with that edge, and a beat the partner drives in four cycles
// is at the DLX in the fourth of them.
//
// Clock: cclk = one "cycle" of the multiplexing tables = 16 bits per lane = 640 ps. A beat of the DL (a 64-byte flit, a training block or a PHY pattern, or four 16-byte short
// idle flits) lasts four cycles = one 64/66 block per lane = 2560 ps. Pins of one direction (lanes in physical order, lane 0 in the low bits):
//   l_raw[2:0]   0 zeros, 1 pattern A, 2 pattern B, 3 sync (PHY signalling: not 64/66 data, not scrambled), 4 64/66 data blocks on the lanes
//   l_bn[5:0]    repeats of x'FF00' before x'FFFF0000' of pattern B
//   l_first      this cycle starts a 64/66 block (l_hdr valid)
//   l_hdr[15:0]  sync header per lane (2 bits, the left bit of '10' is bit 1): 01 data, 10 control, 00 / 11 parity coded
//   l_w[127:0]   the 16 bit word of every lane in this cycle (scrambled for l_raw 4)
//   l_skew[127:0] arrival offset of the lane in ps (16 bit per lane): the lane skew
//   l_start[1:0] a flit starts in this cycle: 1 a 16-byte flit, 2 a 64-byte flit (flit framing is the data link layer's, passed beside the lanes)
//   sb_*         the beat the DLX meant to send (valid in the first cycle of the beat): kind 0 zeros, 1 A, 2 B, 3 sync, 4 training block, 5 flit, 6 four short idle flits
//
// Bit order (DL 2.0 Table 2-2 Engineering note): bytes of a lane block in the order 0 .. 7, the right most bit of each byte first: a lane block is a 64-bit value whose bit 0
// is first on the wire. Cycle 0 of Tables 2-12 .. is the first in time; within a cycle word the lower byte is sent first.
//
// Scrambler (10.3, Figure 10-1): the 23-bit shift register shifts towards OUT (stage 0); OUT feeds stage 22 and is XORed into the stages 20, 15, 7, 4 and 1 (the boxes of the
// figure sit between 21|20, 16|15, 8|7, 5|4, 2|1). The keystream is the OUT sequence; since the register is linear the sequence also obeys
//   k[n+23] = k[n+21] ^ k[n+18] ^ k[n+15] ^ k[n+7] ^ k[n+2] ^ k[n]
// which is what the model below runs (a 23-bit window of the last keystream bits: the window IS the state a receiver captures). The specification gives no seed
// ("each lane may initialise differently"): ks_seed() below.
`timescale 1ps/1ps

package oc_phy_pkg;
  // advance a 23-bit keystream window by 16 bits: {new window, 16 keystream bits (first one in bit 0)}
  function automatic [38:0] ks16(input [22:0] w0);
    reg [22:0] w;
    reg [15:0] b;
    reg nb;
    integer i;
    begin
      w = w0;
      for (i = 0; i < 16; i = i + 1) begin
        b[i] = w[0];
        nb = w[21] ^ w[18] ^ w[15] ^ w[7] ^ w[2] ^ w[0];
        w = {nb, w[22:1]};
      end
      ks16 = {w, b};
    end
  endfunction

  // 64 keystream bits of a window: {window after, bits}
  function automatic [86:0] ks64(input [22:0] w0);
    reg [22:0] w;
    reg [63:0] b;
    reg nb;
    integer i;
    begin
      w = w0;
      for (i = 0; i < 64; i = i + 1) begin
        b[i] = w[0];
        nb = w[21] ^ w[18] ^ w[15] ^ w[7] ^ w[2] ^ w[0];
        w = {nb, w[22:1]};
      end
      ks64 = {w, b};
    end
  endfunction

  function automatic [22:0] ks_seed(input integer lane);
    ks_seed = (23'h1B2C3D ^ (lane * 23'h0F0F1)) | 23'h1;
  endfunction

  // lock on a scrambled training block of unknown kind: bytes 0 .. 4 are x'4B' then four times x'4A' (TS1) / x'45' (TS2) / x'41' (TS3) / x'1E' (deskew) (Table 2-2); returns
  // {ok (bit 87), window after the block (86:64), plaintext (63:0)}
  function automatic [87:0] ks_lock(input [63:0] p);
    reg [39:0] known, k40;
    reg [7:0] fill;
    reg [86:0] r;
    reg [22:0] w;
    integer i;
    reg found;
    reg [87:0] res;
    begin
      res = 88'b0;
      found = 1'b0;
      for (i = 0; i < 4; i = i + 1) begin
        fill = (i == 0) ? 8'h4A : (i == 1) ? 8'h45 : (i == 2) ? 8'h41 : 8'h1E;
        known = {fill, fill, fill, fill, 8'h4B};
        k40 = p[39:0] ^ known;
        w = k40[22:0];
        if (!found && w != 23'b0) begin
          r = ks64(w);
          if (r[39:0] == k40) begin
            found = 1'b1;
            res = {1'b1, r[86:64], p ^ r[63:0]};
          end
        end
      end
      ks_lock = res;
    end
  endfunction
endpackage

// ------------------------------------------------------------------------------------------------------------------------------------------------------------ transmit
module oc_phy_tx (
  input  wire         cclk,
  input  wire [2:0]   b_kind,           // the DLX beat register: valid from a slot edge on (cycle 0), the module remembers it for cycles 1 .. 3
  input  wire [5:0]   b_bn,
  input  wire [63:0]  b_blk,
  input  wire [511:0] b_flit,
  input  wire [7:0]   svf,
  input  wire [31:0]  svaf,
  output reg  [2:0]   l_raw,
  output reg  [5:0]   l_bn,
  output reg          l_first,
  output reg  [1:0]   l_start,
  output reg  [15:0]  l_hdr,
  output reg  [127:0] l_w,
  output reg  [127:0] l_skew,
  output wire         sb_v,
  output wire [2:0]   sb_kind,
  output wire [5:0]   sb_bn,
  output wire [63:0]  sb_blk,
  output wire [511:0] sb_flit
);
  import oc_phy_pkg::*;
  reg [1:0]  ph;                        // cycle of the slot (0 right after a slot edge)
  reg [22:0] win [0:7];
  reg [22:0] n_win [0:7];
  reg [7:0]  prev_odd, flip, cur_par, n_flip, n_cur_par, n_prev_odd;
  reg [2:0]  kind_q;
  reg [5:0]  bn_q;
  reg [63:0] blk_q;
  reg [511:0] flit_q;
  integer    dslots, n_dslots;
  reg        fired, n_fired, par_en;
  reg [2:0]  kind;
  reg [5:0]  bn;
  reg [63:0] blk;
  reg [511:0] flit;
  integer    lane;
  reg [15:0] w16, kw;
  reg [38:0] kr;
  reg [1:0]  h;
  reg [127:0] plain;
  assign sb_v = (ph == 2'd0);
  assign sb_kind = b_kind; assign sb_bn = b_bn; assign sb_blk = b_blk; assign sb_flit = b_flit;
  initial begin
    par_en = $test$plusargs("OC_PARITY");
    ph = 2'd0; kind_q = 0; bn_q = 0; blk_q = 0; flit_q = 0; dslots = 0; fired = 0; prev_odd = 0; flip = 0; cur_par = 0;
    for (lane = 0; lane < 8; lane = lane + 1) win[lane] = ks_seed(lane);
  end

  always @* begin
    kind = (ph == 2'd0) ? b_kind : kind_q; bn = (ph == 2'd0) ? b_bn : bn_q; blk = (ph == 2'd0) ? b_blk : blk_q; flit = (ph == 2'd0) ? b_flit : flit_q;
    l_raw = 3'd0; l_bn = bn; l_first = 1'b0; l_start = 2'd0; l_hdr = 16'b0; l_w = 128'b0; l_skew = 128'b0;
    n_fired = fired; n_dslots = dslots; n_flip = flip; n_cur_par = cur_par; n_prev_odd = prev_odd;
    plain = 128'b0; kw = 16'b0; h = 2'b0; w16 = 16'b0;
    for (lane = 0; lane < 8; lane = lane + 1) n_win[lane] = win[lane];
    if (kind <= 3'd3) begin
      l_raw = kind;
      l_w = {8{(kind == 3'd3) ? 16'h00FF : (kind == 3'd0) ? 16'h0000 : 16'hFF00}};
      if (ph == 2'd0) l_start = 2'd2;               // the first cycle of a PHY pattern beat marks the beat for the receiver
      if (ph == 2'd3) begin n_prev_odd = 8'b0; n_flip = 8'b0; n_cur_par = 8'b0; end
    end else begin
      l_raw = 3'd4;
      for (lane = 0; lane < 8; lane = lane + 1) begin
        case (kind)
          3'd4: w16 = blk[16*ph +: 16];                                       // a training block: the same on every lane
          3'd5: w16 = flit[128*ph + 16*lane +: 16];                           // Table 2-12: cycle c, lane l: flit bytes 16c + 2l + 1 : 16c + 2l
          default: w16 = flit[128*ph + 16*lane +: 16];                        // four 16-byte short idle flits, one per cycle: bytes 2l + 1 : 2l of flit c
        endcase
        plain[16*lane +: 16] = w16;
      end
      if (kind == 3'd5 && svf == 8'd47 && !fired && dslots > svaf) begin     // knob 47 LaneMux: lanes 6 and 7 carry each other's bytes (one flit, before scrambling; the DL content and CRC of a flit are on these lanes in cycle 3, so a sealed flit always shows it)
        w16 = plain[111:96]; plain[111:96] = plain[127:112]; plain[127:112] = w16;
        if (ph == 2'd3) n_fired = 1'b1;
      end
      for (lane = 0; lane < 8; lane = lane + 1) begin
        kr = ks16(win[lane]);
        n_win[lane] = kr[38:16];
        kw = kr[15:0];
        if (kind == 3'd5 && svf == 8'd46 && !fired && dslots > svaf && lane == 5 && ph == 2'd1) begin kw = kw ^ 16'h00F0; n_fired = 1'b1; end   // knob 46 Scrambler: one lane uses a wrong keystream for a cycle
        l_w[16*lane +: 16] = plain[16*lane +: 16] ^ kw;
        n_cur_par[lane] = cur_par[lane] ^ (^plain[16*lane +: 16]);
      end
      if (kind != 3'd4 && svf == 8'd48 && dslots > svaf) l_skew = {16'd0, 16'd0, 16'd0, 16'd0, 16'd2600, 16'd0, 16'd0, 16'd0};   // knob 48 LaneSkew: lane 3 arrives 2600 ps late (> 64 UI)
      if (ph == 2'd0) begin
        l_first = 1'b1;
        for (lane = 0; lane < 8; lane = lane + 1) begin
          if (kind == 3'd4) h = 2'b10;
          else if (par_en && prev_odd[lane]) begin h = flip[lane] ? 2'b11 : 2'b00; n_flip[lane] = ~flip[lane]; end
          else h = 2'b01;
          if (kind != 3'd4 && svf == 8'd39 && !fired && dslots > svaf && lane == 2) begin h = 2'b10; n_fired = 1'b1; end     // knob 39 SyncHdr: a data block with the control header
          if (kind != 3'd4 && svf == 8'd45 && par_en && !fired && dslots > svaf && lane == 4 && prev_odd[lane]) begin h = h ^ 2'b11; n_fired = 1'b1; end   // knob 45 LaneParity: wrong parity header
          l_hdr[2*lane +: 2] = h;
        end
        l_start = (kind == 3'd5) ? 2'd2 : (kind == 3'd6) ? 2'd1 : 2'd0;
      end else if (kind == 3'd6) l_start = 2'd1;
      if (ph == 2'd3) begin
        for (lane = 0; lane < 8; lane = lane + 1) begin
          n_prev_odd[lane] = (kind != 3'd4) && n_cur_par[lane];   // 10.2: the header of the next block says the parity of this block's 64 bits (before scrambling)
          if (kind == 3'd4) n_flip[lane] = 1'b0;                  // after training the first header is always 01
          n_cur_par[lane] = 1'b0;
        end
        if (kind == 3'd5 || kind == 3'd6) n_dslots = dslots + 1;
      end
    end
  end

  always @(posedge cclk) begin
    if (ph == 2'd0) begin kind_q <= b_kind; bn_q <= b_bn; blk_q <= b_blk; flit_q <= b_flit; end
    for (lane = 0; lane < 8; lane = lane + 1) win[lane] <= n_win[lane];
    prev_odd <= n_prev_odd; flip <= n_flip; cur_par <= n_cur_par; fired <= n_fired; dslots <= n_dslots;
    ph <= ph + 2'd1;
  end
endmodule

// ------------------------------------------------------------------------------------------------------------------------------------------------------------ receive
module oc_phy_rx (
  input  wire         cclk,
  input  wire [2:0]   l_raw,
  input  wire [5:0]   l_bn,
  input  wire         l_first,
  input  wire [1:0]   l_start,
  input  wire [15:0]  l_hdr,
  input  wire [127:0] l_w,
  input  wire         sb_v,             // first cycle of the beat (the partner's framing)
  output reg  [2:0]   rx_kind,          // the decoded beat: 0 zeros, 1 A, 2 B, 3 sync, 4 training block, 5 flit (valid in the fourth cycle of the beat, held until the next one)
  output reg  [5:0]   rx_bn,
  output reg  [63:0]  rx_blk,
  output reg  [511:0] rx_flit
);
  import oc_phy_pkg::*;
  reg [22:0] win [0:7];
  reg [7:0]  locked;
  reg [63:0] acc [0:7];                 // words of the cycles 0 .. 2 of the block (descrambled when locked)
  reg [1:0]  cc_q;                      // index of the previous cycle
  reg        ctl_q;
  reg [511:0] fl_q;
  reg [2:0]  k_q;
  reg [5:0]  bn_q;
  reg [63:0] blk_q;
  reg [511:0] flit_q;
  // combinational
  reg [1:0]  cc;
  reg        ctl;
  integer    lane;
  reg [38:0] kr;
  reg [87:0] lk;
  reg [15:0] w16;
  reg [63:0] cur [0:7];
  reg [22:0] n_win [0:7];
  reg [7:0]  n_locked;
  reg [511:0] fl;
  reg [2:0]  n_k;
  reg [5:0]  n_bn;
  reg [63:0] n_blk;
  reg [511:0] n_flit;
  initial begin
    locked = 0; cc_q = 2'd3; ctl_q = 0; fl_q = 0; k_q = 0; bn_q = 0; blk_q = 0; flit_q = 0;
    for (lane = 0; lane < 8; lane = lane + 1) begin win[lane] = 23'h1; acc[lane] = 0; end
  end

  always @* begin
    cc = sb_v ? 2'd0 : cc_q + 2'd1;
    ctl = l_first ? (l_hdr[1:0] == 2'b10) : ctl_q;
    fl = fl_q; n_locked = locked; n_k = k_q; n_bn = bn_q; n_blk = blk_q; n_flit = flit_q;
    w16 = 16'b0; kr = 39'b0; lk = 88'b0;
    for (lane = 0; lane < 8; lane = lane + 1) begin n_win[lane] = win[lane]; cur[lane] = acc[lane]; end
    if (l_raw != 3'd4) begin
      n_locked = 8'b0;                               // PHY patterns are not scrambled: the descrambler locks again on the next training block
      if (cc == 2'd3) begin n_k = l_raw; n_bn = l_bn; end
    end else begin
      for (lane = 0; lane < 8; lane = lane + 1) begin
        w16 = l_w[16*lane +: 16];
        if (locked[lane]) begin
          kr = ks16(win[lane]);
          n_win[lane] = kr[38:16];
          w16 = w16 ^ kr[15:0];
        end
        cur[lane][16*cc +: 16] = w16;
        fl[128*cc + 16*lane +: 16] = w16;              // Table 2-12
      end
      if (cc == 2'd3) begin
        if (ctl) begin
          for (lane = 0; lane < 8; lane = lane + 1) begin
            if (!locked[lane]) begin
              lk = ks_lock(cur[lane]);
              if (lk[87]) begin n_win[lane] = lk[86:64]; n_locked[lane] = 1'b1; cur[lane] = lk[63:0]; end
            end
          end
          n_k = 3'd4; n_blk = cur[0];
        end else begin
          n_k = 3'd5; n_flit = fl;
        end
      end
    end
    rx_kind = n_k; rx_bn = n_bn; rx_blk = n_blk; rx_flit = n_flit;
  end

  always @(posedge cclk) begin
    cc_q <= cc; ctl_q <= ctl; fl_q <= fl; locked <= n_locked; k_q <= n_k; bn_q <= n_bn; blk_q <= n_blk; flit_q <= n_flit;
    for (lane = 0; lane < 8; lane = lane + 1) begin win[lane] <= n_win[lane]; acc[lane] <= cur[lane]; end
  end
endmodule
