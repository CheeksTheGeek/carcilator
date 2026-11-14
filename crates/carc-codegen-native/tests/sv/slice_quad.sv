// Slice marks of a wide four-state variable (lane v9-bpx): `wv` (256 bit) is written in three fields by three blocks and read
// in one field each; the readers wake only when their own field changes (value or unknown plane). `sa` turns X in some cycles
// (an X-only change of bits 31:0), `sc` toggles between known values and x, `sb` never changes its X-ness. Bits 63:32, 223:96 are
// never written (X for the whole run).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic [255:0] wv;
  logic [31:0] sa, sb, sc;
  logic [31:0] ra, rb, rc;
  logic [7:0] rn;
  logic [31:0] sd, rd, re;
  always @(posedge clk) begin
    n <= n + 1;
    sa <= (n % 6 == 4) ? 32'bx : 32'd7;
    sb <= n * 5;
    sc <= (n % 9 == 3) ? {n[15:0], 16'bx} : n * 3;
  end
  // self chain: with 8-step clusters `rd` reads wv[127:96] before the later writer of wv[191:160] in the same cluster (self marks)
  always @(posedge clk) sd <= n * 11;
  always_comb wv[127:96] = sd;
  always_comb rd = wv[127:96] + 32'd2;
  always_comb wv[191:160] = rd ^ 32'h1;
  always_comb re = wv[191:160] + 32'd3;
  always_comb wv[31:0] = sa;
  always_comb wv[95:64] = sb;
  always_comb wv[255:224] = sc;
  always_comb ra = wv[31:0] + 32'd1;
  always_comb rb = wv[95:64] ^ 32'h55;
  always_comb rc = wv[255:224];
  always_comb rn = wv[39:32] | 8'h3;
  always @(negedge clk) begin
    $display("%0d ra=%h rb=%h rc=%h rn=%h re=%h", n, ra, rb, rc, rn, re);
    if (n == 40) $finish;
  end
endmodule
