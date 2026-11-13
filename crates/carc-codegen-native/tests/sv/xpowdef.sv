// A power of known operands is a defined value except a zero base with a negative exponent (LRM 11.4.3, Table 11-4: x), so the
// fast body of a unit may use it (lane v9-opdhry). Units that read a never-written X variable only in the cycles with n % 5 == 3, with:
// a nonzero constant base and a signed exponent that is negative in some cycles (2 ** -2 = 0); a base that is zero in some cycles
// and a signed exponent that is negative in some (0 ** -1 = x: the unit must still give x); the same base with an unsigned
// exponent (0 ** 0 = 1, 0 ** k = 0); the PLRU-tree loop of cva6's tlb.sv (2 ** lvl with an unsigned loop counter).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic [7:0] xs;          // never written: X for the whole run
  integer e = 0;           // signed exponent, -2 .. 3
  logic [3:0] eu = 0;      // unsigned exponent
  integer zb = 0;          // base, 0 in a third of the cycles
  logic [4:0] eu2 = 0;     // unsigned exponent 0 .. 31: 4 ** 16 wraps to 0 at 32 bits, 2 ** 31 is the most negative integer
  integer ra, rb, rc, rd, rf, rg;
  always_comb ra = (2 ** e) + ((n % 5 == 3) ? xs[0] : 0);
  always_comb rb = (zb ** e) + ((n % 5 == 3) ? xs[0] : 0);
  always_comb rc = (zb ** eu) + ((n % 5 == 3) ? xs[0] : 0);
  always_comb begin : plru
    rd = 0;
    for (int unsigned lvl = 0; lvl < 4; lvl++) rd = rd + ((2 ** lvl) - 1) * (n % 3) + ((n % 5 == 3) ? xs[lvl] : 0);
  end
  always_comb rf = 4 ** eu2;
  always_comb rg = (2 ** eu2) + ((n % 5 == 3) ? xs[1] : 0);
  always @(posedge clk) begin
    n <= n + 1;
    eu2 <= n % 32;
    e <= (n % 6) - 2;
    eu <= n % 5;
    zb <= (n % 3 == 0) ? 0 : 3;
  end
  integer k = 0;
  always @(negedge clk) begin
    $display("%0d e=%0d eu=%0d zb=%0d ra=%0d rb=%0d rc=%0d rd=%0d rf=%0d rg=%0d", n, e, eu, zb, ra, rb, rc, rd, rf, rg);
    k = k + 1;
    if (k == 60) $finish;
  end
endmodule
