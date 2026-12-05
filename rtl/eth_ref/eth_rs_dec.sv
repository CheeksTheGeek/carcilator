// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference RS-FEC decoder of RS(528,514) (IEEE 802.3-2022 91.5.3.3, 108.5.3.2: t = 7) and RS(544,514) (91.5.3.3, 119.2.5.3: t = 15) over GF(2^10) (x^10 + x^3 + 1,
// generator polynomial g(x) = prod (x - alpha^j), j = 0 .. N - 515), written independently of crates/eth: the syndromes S_j = r(alpha^j), the Berlekamp-Massey algorithm for the error locator
// (a locator of degree above t, a number of roots in the shortened codeword other than its degree, or a nonzero syndrome after the correction flags the codeword uncorrectable), the Chien search
// and Forney's formula (first consecutive root alpha^0: e = X Omega(X^-1) / Lambda'(X^-1)). One codeword per `start`; the corrected message symbols and the flag are on the outputs one clock later.
//
//   +FAULT=n  240 ETH-S8 / ETH-Q5 a codeword with exactly t symbol errors is flagged uncorrectable   241 an uncorrectable codeword is not flagged   242 the first corrected symbol is wrong
`timescale 1ps/1ps

module eth_rs_dec #(
  parameter int N = 528
) (
  input  logic              clk,
  input  logic [7:0]        fault,
  input  logic              start,
  input  logic [5439:0]     rx,
  output logic [5139:0]     dmsg,
  output logic              flagged,
  output logic              valid
);
  localparam integer T2 = N - 514;
  localparam integer T = T2 / 2;
  `include "eth_rs_fn.svh"

  integer i, j, k, nn, pp, ll, mm, nroots, tt, first_fix;
  reg [9:0] syn [0:31];
  reg [9:0] lam [0:31];
  reg [9:0] bp [0:31];
  reg [9:0] tp [0:31];
  reg [9:0] omg [0:31];
  integer rootpos [0:31];
  reg [9:0] dlt, bb, coef, v, xv, num, den, ev, sacc, ainv;
  reg bad;

  function automatic [9:0] ginv(input [9:0] a);
    begin
      ginv = gexp[1023 - glog[a]];
    end
  endfunction
  function automatic [9:0] gpow(input integer e);   // alpha^e, e any integer
    integer ee;
    begin
      ee = e % 1023;
      if (ee < 0) ee = ee + 1023;
      gpow = gexp[ee];
    end
  endfunction

  initial begin
    rs_init;
    valid = 1'b0; flagged = 1'b0; dmsg = 5140'd0;
  end

  always @(posedge clk) begin
    valid <= 1'b0;
    if (start) begin
      for (i = 0; i < N; i = i + 1) cw[i] = rx[10 * i +: 10];
      bad = 1'b0;
      // the syndromes
      for (j = 0; j < T2; j = j + 1) begin
        sacc = 10'd0;
        ainv = gpow(j);
        for (i = 0; i < N; i = i + 1) sacc = gmul(sacc, ainv) ^ cw[i];
        syn[j] = sacc;
      end
      // Berlekamp-Massey
      for (j = 0; j <= T2; j = j + 1) begin lam[j] = 10'd0; bp[j] = 10'd0; end
      lam[0] = 10'd1; bp[0] = 10'd1; ll = 0; mm = 1; bb = 10'd1;
      for (nn = 0; nn < T2; nn = nn + 1) begin
        dlt = syn[nn];
        for (i = 1; i <= ll; i = i + 1) dlt = dlt ^ gmul(lam[i], syn[nn - i]);
        if (dlt == 10'd0) mm = mm + 1;
        else if (2 * ll <= nn) begin
          for (i = 0; i <= T2; i = i + 1) tp[i] = lam[i];
          coef = gmul(dlt, ginv(bb));
          for (i = 0; i + mm <= T2; i = i + 1) lam[i + mm] = lam[i + mm] ^ gmul(coef, bp[i]);
          ll = nn + 1 - ll;
          for (i = 0; i <= T2; i = i + 1) bp[i] = tp[i];
          bb = dlt; mm = 1;
        end else begin
          coef = gmul(dlt, ginv(bb));
          for (i = 0; i + mm <= T2; i = i + 1) lam[i + mm] = lam[i + mm] ^ gmul(coef, bp[i]);
          mm = mm + 1;
        end
      end
      if (ll > T) bad = 1'b1;
      // the Chien search over the positions (powers) of the shortened codeword
      nroots = 0;
      if (!bad) begin
        for (pp = 0; pp < 1023; pp = pp + 1) begin
          xv = gpow(-pp);
          v = 10'd0;
          for (k = ll; k >= 0; k = k - 1) v = gmul(v, xv) ^ lam[k];
          if (v == 10'd0) begin
            if (pp >= N || nroots >= 31) bad = 1'b1;
            else begin rootpos[nroots] = pp; nroots = nroots + 1; end
          end
        end
        if (nroots != ll) bad = 1'b1;
      end
      // Forney
      if (!bad && ll > 0) begin
        for (k = 0; k < T2; k = k + 1) begin
          sacc = 10'd0;
          for (i = 0; i <= k && i <= ll; i = i + 1) sacc = sacc ^ gmul(lam[i], syn[k - i]);
          omg[k] = sacc;
        end
        first_fix = 1;
        for (k = 0; k < nroots; k = k + 1) begin
          xv = gpow(-rootpos[k]);
          num = 10'd0;
          for (i = T2 - 1; i >= 0; i = i - 1) num = gmul(num, xv) ^ omg[i];
          num = gmul(gpow(rootpos[k]), num);
          den = 10'd0;
          for (i = 1; i <= ll; i = i + 2) den = den ^ gmul(lam[i], gpow(-rootpos[k] * (i - 1)));
          if (den == 10'd0) bad = 1'b1;
          else begin
            ev = gmul(num, ginv(den));
            if (fault == 8'd242 && first_fix) begin ev = ev ^ 10'd1; first_fix = 0; end
            cw[N - 1 - rootpos[k]] = cw[N - 1 - rootpos[k]] ^ ev;
          end
        end
        // the corrected word must be a codeword
        for (j = 0; j < T2; j = j + 1) begin
          sacc = 10'd0;
          ainv = gpow(j);
          for (i = 0; i < N; i = i + 1) sacc = gmul(sacc, ainv) ^ cw[i];
          if (sacc != 10'd0) bad = 1'b1;
        end
      end
      if (fault == 8'd240 && ll == T && !bad) bad = 1'b1;
      if (fault == 8'd241) bad = 1'b0;
      flagged <= bad;
      for (i = 0; i < 514; i = i + 1) dmsg[10 * i +: 10] <= cw[i];
      valid <= 1'b1;
    end
  end
endmodule
