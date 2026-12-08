// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Lane-level HMC-30G-VSR physical layer, logical sub-block, full width (16 lanes). Written from HMC 2.1 (Link Serialization Table 3, Scrambling and Descrambling Table 6,
// Training Sequence Table 7, Lane Reversal, Lane Polarity), independently of crates/hmc/src/phy.rs.
//
//   Serialization: a beat is 128 bits = 8 unit intervals (UI) on 16 lanes; lane l carries beat bit 16*u + l in UI u (u = 0 first).
//   Scrambling:    per-lane PRBS31 1 + x^-28 + x^-31 (2.x): the lane's scrambling bit sequence obeys s[m] = s[m-28] ^ s[m-31]; the bit sent is data XOR s (the LSB of the
//                  LFSR). The seed of each lane is this module's own choice (the spec only says that seeding values vary per lane); an LFSR advances every UI of every beat.
//   TS1:           the 16-bit character 1111_0000_LLLL_SSSS sent bit 0 first (= low byte {LLLL,SSSS} in the first beat, 0xF0 in the second); L = 0xC on the highest numbered
//                  lane, 0x3 on the lowest, 0x5 elsewhere; S counts the TS1 characters, one step every HOLD characters (1, 2 or 4).
//   Beats carry a sideband k: 0 idle (nothing on the lanes), 1 PRBS (zero data), 2 TS1, 3 FLIT (a NULL FLIT is the zero FLIT).
//
// hmc_phy_tx: FLIT-level beat -> the line bits at the far end's pins. Board: rev_i = lane reversal of the wire (external lane l is internal lane 15 - l), inv_i = pin lanes whose
//   polarity is inverted. Combinational in (k, d) and the registered state; the state advances at the clock edge. Fault knobs (one rule each, see tools/hmc/run_all.sh):
//     2  PH1  from the 6th beat of a training the training stream is generated with 1 + x^-27 + x^-31 (back to correct from the first TS1 beat on)
//     4  PH2  lane 1 is seeded like lane 0
//     6  PH3  lane 2 is seeded with zero (its scrambled stream never changes)
//     8  PH4  the TS1 sequence skips a value after the 5th character
//    10  PH5  the polarity of lane 3 toggles at every training after the first
//    12  PH5  the wire's lane reversal toggles at every training after the first
//    14  PH4  lane 5 sends the lane field 0x9
//
// hmc_phy_rx: the line bits at this end's pins -> the FLIT-level beat. It learns each lane's scrambling sequence from the first 32 UI of a stream (the first 31 digits are 31
//   consecutive digits of the sequence, the 32nd fixes the lane's polarity: an inverted sequence breaks s[m] = s[m-28] ^ s[m-31]), descrambles, detects lane reversal from the
//   first TS1 character (lane field 0xC on pin lane 0) and presents the lanes in logical order. det_rev / det_inv show what it found. The first 4 beats of a stream are known to
//   carry zero data and are presented as zero.
`timescale 1ps/1ps

module hmc_phy_tx (
  input  logic         clk,
  input  logic         rst_n,
  input  logic [1:0]   k,
  input  logic [127:0] d,
  input  logic [7:0]   fault,
  input  logic [2:0]   hold,
  input  logic         rev_i,
  input  logic [15:0]  inv_i,
  output logic [127:0] line
);
  logic [16*31-1:0] lf, nlf;      // per-lane scrambler register, bit 0 of a lane's slice is the output
  logic [16*31-1:0] bd, nbd;      // generator of the PH1 fault
  logic             on, seen_ts1, seen_before, tflip, ts_half;
  logic [1:0]       last_k;
  logic [7:0]       nb;
  logic [5:0]       ts_chars;

  function automatic [30:0] seedf(input integer l);
    reg [31:0] x;
    begin
      x = (l + 1) * 32'h2545F491;
      x = {x[24:0], x[31:25]} ^ 32'h6C078965;
      seedf = x[30:0] | 31'd1;
    end
  endfunction

  logic start, half_c, seen_c, tflip_c, rev_c, bad_on, train_gen;
  logic [7:0]  nb_c;
  logic [5:0]  chars_c;
  logic [15:0] inv_c;
  logic [30:0] cur, cb;
  logic [7:0]  pb [0:15];
  logic [3:0]  field, seq;
  logic [127:0] scr, ln;
  integer l, u, to, skip;
  logic p, s, fb;

  always_comb begin
    start   = (k != 2'd0) && !on;
    nb_c    = start ? 8'd0 : nb;
    half_c  = (last_k == 2'd2) ? ts_half : 1'b0;
    chars_c = (last_k == 2'd2) ? ts_chars : 6'd0;
    seen_c  = (start ? 1'b0 : seen_ts1) | (k == 2'd2);
    tflip_c = (start && seen_before) ? ~tflip : tflip;
    rev_c   = rev_i ^ ((fault == 8'd12) && tflip_c);
    inv_c   = inv_i ^ ((fault == 8'd10 && tflip_c) ? 16'h0008 : 16'h0000);
    // the byte each lane sends in this beat
    skip = (fault == 8'd8 && chars_c >= 6'd5) ? 1 : 0;
    seq  = (chars_c / hold + skip) % 16;
    for (l = 0; l < 16; l = l + 1) begin
      field = (l == 15) ? 4'hC : (l == 0) ? 4'h3 : 4'h5;
      if (fault == 8'd14 && l == 5) field = 4'h9;
      for (u = 0; u < 8; u = u + 1) begin
        if (k == 2'd1) p = 1'b0;
        else if (k == 2'd2) p = half_c ? (u >= 4) : ({field, seq} >> u) & 1'b1;
        else p = d[u * 16 + l];
        ln[u * 16 + l] = p;
      end
    end
    // scramble: the line bit is data ^ the lane's sequence; the PH1 fault replaces the generator while the training stream (zero data before the first TS1) is sent
    nlf = lf;
    nbd = bd;
    for (l = 0; l < 16; l = l + 1) begin
      cur = start ? seedf(l) : lf[l * 31 +: 31];
      if (start && fault == 8'd4 && l == 1) cur = seedf(0);
      if (start && fault == 8'd6 && l == 2) cur = 31'd0;
      cb = (nb_c == 8'd5) ? cur : bd[l * 31 +: 31];
      for (u = 0; u < 8; u = u + 1) begin
        train_gen = (fault == 8'd2) && (nb_c >= 8'd5) && !seen_c && (k == 2'd1 || ln[u * 16 + l] == 1'b0);
        s = cur[0];
        fb = cur[0] ^ cur[3];
        cur = {fb, cur[30:1]};
        if (train_gen) begin
          s = cb[0];
          fb = cb[0] ^ cb[4];
          cb = {fb, cb[30:1]};
        end
        scr[u * 16 + l] = s;
      end
      nlf[l * 31 +: 31] = cur;
      nbd[l * 31 +: 31] = cb;
    end
    // orientation of the wire
    line = 128'd0;
    for (l = 0; l < 16; l = l + 1) begin
      to = rev_c ? 15 - l : l;
      for (u = 0; u < 8; u = u + 1)
        line[u * 16 + to] = (k == 2'd0) ? 1'b0 : (ln[u * 16 + l] ^ scr[u * 16 + l] ^ inv_c[to]);
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      on <= 1'b0; seen_ts1 <= 1'b0; seen_before <= 1'b0; tflip <= 1'b0; ts_half <= 1'b0;
      last_k <= 2'd0; nb <= 8'd0; ts_chars <= 6'd0; lf <= '0; bd <= '0;
    end else begin
      on <= (k != 2'd0);
      last_k <= k;
      if (k != 2'd0) begin
        lf <= nlf;
        bd <= nbd;
        seen_ts1 <= seen_c;
        seen_before <= 1'b1;
        tflip <= tflip_c;
        nb <= (nb_c == 8'hFF) ? nb_c : nb_c + 8'd1;
      end
      if (k == 2'd2) begin
        if (!half_c) begin ts_half <= 1'b1; ts_chars <= chars_c; end
        else begin ts_half <= 1'b0; ts_chars <= chars_c + 6'd1; end
      end
    end
  end
endmodule

module hmc_phy_rx (
  input  logic         clk,
  input  logic         rst_n,
  input  logic [1:0]   k,
  input  logic [127:0] line,
  output logic [127:0] d,
  output logic         det_rev,
  output logic [15:0]  det_inv
);
  logic [16*31-1:0] h, nh;   // per lane: the last 31 digits of the sequence, bit 0 the most recent
  logic [15:0]      inv_r, inv_n;
  logic [2:0]       bc;
  logic             on, rev_r, rev_n;
  logic [1:0]       last_k;
  logic [127:0]     plain;
  logic [30:0]      hh;
  logic             iv, x, pred, pl;
  logic [2:0]       bc_c;
  integer l, u, idx, lg;

  always_comb begin
    bc_c = on ? bc : 3'd0;
    nh = h;
    inv_n = inv_r;
    plain = 128'd0;
    for (l = 0; l < 16; l = l + 1) begin
      hh = h[l * 31 +: 31];
      iv = inv_r[l];
      for (u = 0; u < 8; u = u + 1) begin
        x = line[u * 16 + l];
        idx = bc_c * 8 + u;
        pl = 1'b0;
        if (bc_c < 3'd4) begin
          if (idx < 31) hh = {hh[29:0], x};
          else begin
            pred = hh[27] ^ hh[30];
            iv = x ^ pred;
            hh = hh ^ {31{iv}};
            hh = {hh[29:0], pred};
          end
        end else begin
          pred = hh[27] ^ hh[30];
          pl = x ^ iv ^ pred;
          hh = {hh[29:0], pred};
        end
        plain[u * 16 + l] = pl;
      end
      nh[l * 31 +: 31] = hh;
      inv_n[l] = iv;
    end
    // lane reversal: the first TS1 character puts 0xC on logical lane 15 and 0x3 on logical lane 0, i.e. on pin lane 0 / 15 when the wire is reversed
    rev_n = rev_r;
    if (k == 2'd2 && last_k != 2'd2)
      rev_n = plain[6*16] & plain[7*16] & ~plain[4*16] & ~plain[5*16] & plain[4*16+15] & plain[5*16+15] & ~plain[6*16+15] & ~plain[7*16+15];
    d = 128'd0;
    for (l = 0; l < 16; l = l + 1) begin
      lg = (rev_r && k != 2'd2) ? 15 - l : l;
      for (u = 0; u < 8; u = u + 1)
        d[u * 16 + lg] = plain[u * 16 + l];
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      h <= '0; inv_r <= 16'd0; bc <= 3'd0; on <= 1'b0; rev_r <= 1'b0; last_k <= 2'd0;
    end else begin
      on <= (k != 2'd0);
      last_k <= k;
      if (k != 2'd0) begin
        h <= nh;
        inv_r <= inv_n;
        rev_r <= rev_n;
        bc <= (bc_c == 3'd4) ? bc_c : bc_c + 3'd1;
      end
    end
  end

  assign det_rev = rev_r;
  assign det_inv = inv_r;
endmodule
