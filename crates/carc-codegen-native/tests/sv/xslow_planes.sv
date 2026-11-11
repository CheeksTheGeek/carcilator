// Wide (> 128 bits) four-state variables read and written in place by the four-state body of a unit (lane v8-xslow):
// X in the data, constant stores at and across 64-bit limb boundaries, overlapping part-selects, indexed part-selects
// whose index is X (LRM 11.5.1: a read gives X, a write has no effect) or partly outside the vector (the bits outside
// read X, the write drops them), and an element of a packed array selected again (a select of a select).
// The self-checks compute the expected value with shifts and masks in a clocked process, and print FAIL on a mismatch.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer cyc = 0;
  reg [7:0] ix, jx, kx;
  reg xk;          // never driven: X for the whole run, so every unit that reads it runs its four-state body
  reg [199:0] sv;
  reg [3:0][59:0] pk;
  reg [199:0] w1, w2, w3;
  reg [7:0] r1;
  reg [19:0] r2;
  reg [59:0] r3;
  reg [11:0] r4;
  reg [239:0] w4;
  reg [1199:0] big, wb;    // wider than any four-state value type of the emitter (1024 bits)
  reg [21:0] rb;
  // (a) a store at an index that is X writes nothing; constant stores straddle limb 0/1 and start limb 2
  always_comb begin
    w1 = 200'd0;
    w1[ix +: 8] = 8'hff;
    w1[60 +: 8] = w1[60 +: 8] | sv[0 +: 8];
    w1[128 +: 4] = sv[190 +: 4];
  end
  // (b) overlapping part-selects at a run-time index: the second store covers half of the first
  always_comb begin
    w2 = 200'd0;
    w2[jx +: 16] = 16'hbeef;
    w2[jx + 8 +: 16] = 16'h1234;
  end
  // (b2) the same, but the stored value is X (the unit always runs its four-state body), the index may be partly or
  // wholly outside the vector (the bits outside are dropped, LRM 11.5.1) and the second store overwrites X by known bits
  always_comb begin
    w3 = 200'd0;
    w3[kx +: 16] = {16{xk}};
    w3[kx + 8 +: 16] = 16'h1234;
  end
  // (c) reads at a run-time index: X index reads X, bits outside the vector read X
  always_comb begin
    r1 = sv[ix +: 8];
    r2 = sv[jx +: 20];
  end
  // (d) an element of a packed array, then a part of the element
  always_comb begin
    r3 = pk[ix[2:0]];
    r4 = pk[ix[2:0]][jx[5:0] +: 12];
  end
  // (e) a loop whose stores start at 0, 60, 120 and 180: every one but the first crosses a limb boundary
  always_comb begin
    w4 = 240'd0;
    for (int i = 0; i < 4; i++) w4[i*60 +: 60] = sv[i*50 +: 60] ^ pk[i];
  end

  // (f) a variable of 1200 bits: a part read at a run-time index, part stores at run-time and constant positions
  always_comb begin
    rb = big[ix * 5 +: 22];
    wb = 1200'd0;
    wb[{kx, 2'b00} +: 22] = sv[21:0];
    wb[1000 +: 22] = sv[43:22] ^ big[63:42];
    wb[1178 +: 22] = sv[65:44];
  end

  function automatic [7:0] rd8(input [199:0] v, input [7:0] i);
    reg [199:0] sh;
    integer k;
    begin
      if ($isunknown(i)) rd8 = 8'bx;
      else begin
        sh = (v >> i);
        for (k = 0; k < 8; k++) rd8[k] = (i + k >= 200) ? 1'bx : sh[k];
      end
    end
  endfunction

  reg [199:0] e1, e2, e4;
  reg [1199:0] e6;
  reg [21:0] e7;
  reg [1199:0] bsh;
  integer k;
  reg [7:0] e3;
  reg [11:0] e5;
  reg [59:0] el;
  integer fails = 0;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    ix <= cyc[2] ? 8'bx : (cyc * 7 + 3);
    jx <= cyc[3] ? 8'bzzxx0011 : ((cyc * 13 + 1) % 177);
    kx <= (cyc[2] & cyc[3]) ? 8'bx : (cyc * 37 + 11);
    sv <= {sv[198:0], sv[199] ^ cyc[0]} ^ {25{8'h5a}};
    if (cyc[3]) sv[75:70] <= 6'bxxxxxx;
    if (cyc[4]) sv[199:190] <= 10'bzzzzzzzzzz;
    big <= {big[1198:0], big[1199] ^ cyc[0]} ^ {150{8'h5a}};
    if (cyc[3]) big[1000:990] <= 11'bxxxxxxxxxxx;
    if (cyc[4]) big[1199:1190] <= 10'bzzzzzzzzzz;
    pk[0] <= pk[0] + 60'd1;
    pk[1] <= {pk[1][58:0], 1'b1};
    pk[2] <= pk[2] ^ {60{cyc[1]}};
    pk[3] <= cyc[2] ? {60{1'bx}} : pk[3] + sv[59:0];
    if (cyc < 120) begin
      $display("%0d rb=%b wb=%b ix=%b jx=%b kx=%b w1=%b w2=%b w3=%b r1=%b r2=%b r3=%b r4=%b w4=%b", cyc, rb, wb, ix, jx, kx, w1, w2, w3, r1, r2, r3, r4, w4);
      // (a)
      e1 = $isunknown(ix) ? 200'd0 : (200'hff << ix);
      e1[67:60] = e1[67:60] | sv[7:0];
      e1[131:128] = sv[193:190];
      if (w1 !== e1) begin fails++; $display("FAIL a cyc=%0d", cyc); end
      // (b): a known jx writes beef, then 1234 eight bits higher; an unknown jx writes nothing
      e2 = 200'd0;
      if (!$isunknown(jx)) begin
        e2 = e2 | (200'hbeef << jx);
        e2 = (e2 & ~(200'hffff << (jx + 8))) | (200'h1234 << (jx + 8));
      end
      if (w2 !== e2) begin fails++; $display("FAIL b cyc=%0d", cyc); end
      // (b2): in-range bits of the first store are X, the second store's known bits replace them
      e4 = 200'd0;
      if (!$isunknown(kx)) begin
        for (k = 0; k < 16; k++) if (kx + k < 200) e4[kx + k] = 1'bx;
        for (k = 0; k < 16; k++) if (kx + 8 + k < 200) e4[kx + 8 + k] = (16'h1234 >> k) & 1'b1;
      end
      if (w3 !== e4) begin fails++; $display("FAIL b2 cyc=%0d", cyc); end
      // (c)
      e3 = rd8(sv, ix);
      if (r1 !== e3) begin fails++; $display("FAIL c1 cyc=%0d", cyc); end
      if ($isunknown(jx) && r2 !== 20'bx) begin fails++; $display("FAIL c2 cyc=%0d", cyc); end
      // (d): an element index of 4 or more is outside the array
      if (!$isunknown(ix) && ix[2] === 1'b1 && r3 !== 60'bx) begin fails++; $display("FAIL d1 cyc=%0d", cyc); end
      // (d2): a part of an element: the bits past the element read X, an unknown index reads X
      if (!$isunknown(ix) && ix[2] === 1'b0) begin
        if ($isunknown(jx[5:0])) e5 = 12'bx;
        else begin
          el = pk[ix[1:0]];
          for (k = 0; k < 12; k++) e5[k] = (jx[5:0] + k >= 60) ? 1'bx : el[jx[5:0] + k];
        end
        if (r4 !== e5) begin fails++; $display("FAIL d2 cyc=%0d", cyc); end
      end
    end
    if (cyc < 120) begin
      // (f): the read gives X for an unknown index and for the bits past the vector; the stores drop the bits past it
      if ($isunknown(ix)) e7 = 22'bx;
      else begin
        bsh = big >> (ix * 5);
        for (k = 0; k < 22; k++) e7[k] = (ix * 5 + k >= 1200) ? 1'bx : bsh[k];
      end
      if (rb !== e7) begin fails++; $display("FAIL f1 cyc=%0d", cyc); end
      e6 = 1200'd0;
      if (!$isunknown(kx)) for (k = 0; k < 22; k++) if ({kx, 2'b00} + k < 1200) e6[{kx, 2'b00} + k] = sv[k];
      for (k = 0; k < 22; k++) e6[1000 + k] = sv[22 + k] ^ big[42 + k];
      for (k = 0; k < 22; k++) e6[1178 + k] = sv[44 + k];
      if (wb !== e6) begin fails++; $display("FAIL f2 cyc=%0d", cyc); end
    end
    if (cyc == 120) begin
      $display("fails=%0d", fails);
      $finish;
    end
  end
  initial begin
    sv = {5{40'h0123456789}};
    pk = {4{60'h0fedcba98765432}};
    ix = 8'd3;
    big = {30{40'hfedcba9876}};
    kx = 8'd7;
    jx = 8'd5;
  end
endmodule
