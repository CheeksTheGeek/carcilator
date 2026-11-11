// Index-select loops over four-state invariants (the branch-history read of VeeR-EL2: `for (j < 256) if (addr == 8'(j)) rd = tbl[j]`).
// The loop runs only the iterations a guard can take when the invariant is known, and none when it holds X or Z (an equality with an
// unknown bit is not true, LRM 11.4.5): checked with an address that is X, partly X, Z, out of the loop's range (a 9-bit address against
// 256 iterations), and two guards on different addresses in one loop. The data is never X here, so the checks are of the guards only.
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  reg [7:0] a1;
  reg [8:0] a2;
  reg [7:0] a3;
  reg [511:0] tbl;
  reg [1:0] r1, r2, r3, r4;
  reg [7:0] hits;
  integer cyc = 0;
  initial for (int i = 0; i < 256; i++) tbl[i*2 +: 2] = i[1:0] ^ i[3:2] ^ 2'b01;
  always_comb begin
    r1 = 2'b11;
    for (int j = 0; j < 256; j++) if (a1 == 8'(j)) r1 = tbl[j*2 +: 2];
  end
  always_comb begin
    r2 = 2'b00;
    for (int j = 0; j < 256; j++) if (a2 == 9'(j)) r2 = ~tbl[j*2 +: 2];
  end
  always_comb begin
    r3 = 2'b00; r4 = 2'b00;
    for (int j = 0; j < 256; j++) begin
      if (a1 == 8'(j)) r3 = tbl[j*2 +: 2] ^ 2'b10;
      if (a3 == 8'(j)) r4 = tbl[(255 - j)*2 +: 2];
    end
  end
  always_comb begin
    hits = '0;
    for (int j = 0; j < 8; j++) if (a3[2:0] == 3'(j)) hits[j] = 1'b1;
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    case (cyc % 12)
      0: begin a1 <= 8'd7;      a2 <= 9'd300; a3 <= 8'd255; end
      1: begin a1 <= 8'd200;    a2 <= 9'd255; a3 <= 8'd0;   end
      2: begin a1 <= 8'bx;      a2 <= 9'd3;   a3 <= 8'd3;   end
      3: begin a1 <= 8'd1;      a2 <= 9'bx;   a3 <= 8'bz;   end
      4: begin a1 <= 8'b0000_x001; a2 <= 9'd256; a3 <= 8'd9; end
      5: begin a1 <= 8'bzzzz_zzzz; a2 <= 9'd0;   a3 <= 8'd10; end
      6: begin a1 <= 8'd255;    a2 <= 9'd511; a3 <= 8'd255; end
      default: begin a1 <= a1 + 8'd13; a2 <= a2 + 9'd29; a3 <= a3 + 8'd7; end
    endcase
    if (cyc < 48) $display("%0d a1=%b a2=%b a3=%b r1=%b r2=%b r3=%b r4=%b hits=%b", cyc, a1, a2, a3, r1, r2, r3, r4, hits);
    if (cyc == 48) $finish;
  end
endmodule
