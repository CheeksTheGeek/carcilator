// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Shared pieces of the reference RS-FEC transmitters (eth_rsfec_tx.sv, eth_rs25_tx.sv), included inside the module body: the GF(2^10) tables and generator polynomial
// g(x) = prod (x - alpha^j) of IEEE 802.3-2022 91.5.2.7 (task rs_init, T2 parity symbols), the 64B/66B to 256B/257B transcoder of 91.5.2.5 (task transcode: blk[4g .. 4g+3] -> xb)
// and the parity task (rs_parity: msg[0..513] -> par[0..T2-1], the first symbol is the highest power).
  reg [9:0] gexp [0:2045];
  reg [9:0] glog [0:1023];
  reg [9:0] gen [0:30];
  reg [65:0] blk [0:79];
  reg [5139:0] mb;
  reg [1284:0] amm;
  reg [63:0] amp [0:19];
  reg [319:0] row [0:3];
  reg [9:0] msg [0:513];
  reg [9:0] cw [0:543];
  reg [9:0] par [0:30];
  reg [7:0] bip3 [0:19];
  reg [256:0] xb;
  reg [255:0] pay;
  reg [1:0] unused_rs_fn;
  function automatic [9:0] gmul(input [9:0] p, input [9:0] q);
    begin
      if (p == 0 || q == 0) gmul = 10'd0;
      else gmul = gexp[{1'b0, glog[p]} + {1'b0, glog[q]}];
    end
  endfunction

  // transcode blk[4 * g .. 4 * g + 3] into xb (91.5.2.5): bit 0 of xb is the first bit transmitted
  task transcode(input integer g, input integer badgrp);
    integer jj, cc, bb, allc, valid, firstc;
    begin
      allc = 1; valid = 1; firstc = -1;
      for (jj = 0; jj < 4; jj = jj + 1) begin
        if (!(blk[4 * g + jj][0] == 1'b0 && blk[4 * g + jj][1] == 1'b1)) allc = 0;
        if (blk[4 * g + jj][0] == blk[4 * g + jj][1]) valid = 0;
        if (firstc < 0 && blk[4 * g + jj][0] == 1'b1) firstc = jj;
      end
      for (jj = 0; jj < 4; jj = jj + 1) for (bb = 0; bb < 64; bb = bb + 1) pay[64 * jj + bb] = blk[4 * g + jj][2 + bb];
      xb = 257'h0;
      if (allc && !badgrp) begin
        xb[0] = 1'b1;
        for (jj = 0; jj < 4; jj = jj + 1) for (bb = 0; bb < 64; bb = bb + 1) xb[64 * jj + 1 + bb] = pay[64 * jj + bb];
      end else begin
        xb[0] = 1'b0;
        cc = 0;
        if (valid && !badgrp) begin
          for (jj = 0; jj < 4; jj = jj + 1) xb[jj + 1] = blk[4 * g + jj][1];
          cc = firstc;
        end else begin
          for (jj = 0; jj < 4; jj = jj + 1) xb[jj + 1] = 1'b1;
        end
        // omit payload bits 64 cc + 4 .. 64 cc + 7
        for (bb = 0; bb < 64 * cc + 4; bb = bb + 1) xb[5 + bb] = pay[bb];
        for (bb = 0; bb < 256 - (64 * cc + 8); bb = bb + 1) xb[64 * cc + 9 + bb] = pay[64 * cc + 8 + bb];
      end
      // scramble the first five bits
      for (bb = 0; bb < 5; bb = bb + 1) xb[bb] = xb[bb] ^ ((bb == 0) ? xb[8] : (bb == 1) ? xb[9] : (bb == 2) ? xb[10] : (bb == 3) ? xb[11] : xb[12]);
    end
  endtask

  task rs_init;
    integer ri, rj;
    reg [9:0] ra;
    begin
    ra = 10'd1;
    for (ri = 0; ri < 1023; ri = ri + 1) begin
      gexp[ri] = ra; glog[ra] = ri[9:0];
      ra = {ra[8:0], 1'b0} ^ (ra[9] ? 10'h009 : 10'h000);
    end
    for (ri = 1023; ri < 2046; ri = ri + 1) gexp[ri] = gexp[ri - 1023];
    // g(x) = prod_{rj=0}^{T2-1} (x - alpha^rj): gen[ri] is the coefficient of x^ri
    for (ri = 0; ri <= T2; ri = ri + 1) gen[ri] = 10'd0;
    gen[0] = 10'd1;
    for (rj = 0; rj < T2; rj = rj + 1) begin
      for (ri = rj + 1; ri >= 1; ri = ri - 1) gen[ri] = gen[ri - 1] ^ gmul(gen[ri], gexp[rj]);
      gen[0] = gmul(gen[0], gexp[rj]);
    end
    end
  endtask

  task rs_parity;
    integer pi, pj;
    reg [9:0] ptmp;
    begin
      for (pi = 0; pi < T2; pi = pi + 1) par[pi] = 10'd0;
      for (pi = 0; pi < 514; pi = pi + 1) begin
        ptmp = msg[pi] ^ par[T2 - 1];
        for (pj = T2 - 1; pj >= 1; pj = pj - 1) par[pj] = par[pj - 1] ^ gmul(ptmp, gen[pj]);
        par[0] = gmul(ptmp, gen[0]);
      end
    end
  endtask
