// Gated and derived clocks over dispatching units, a unit with a side effect (it always runs, so
// its group is straight-line between the dispatching ones), two clocks writing one array, a
// change trigger and both edges of one source: the sparse round (fired-group bitset) must keep the
// run and commit order of the dense round.
module t;
  reg clk = 0;
  reg [15:0] lfsr = 16'hace1;
  reg [7:0] en = 0;
  wire g0 = clk & en[0];
  wire g1 = clk & en[1];
  wire g2 = clk & en[2];
  wire g3 = ~clk & en[3];
  wire g4 = clk & en[4];
  reg [7:0] mem [0:7];
  reg [7:0] a = 0, b = 0, c = 0, d = 0, e = 0;
  reg [15:0] sum = 0;
  reg [3:0] ptr = 0;
  integer cyc = 0;
  integer i;
  initial for (i = 0; i < 8; i = i + 1) mem[i] = i;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
    en <= lfsr[7:0];
    cyc <= cyc + 1;
    ptr <= ptr + 1;
  end
  always @(posedge g0) begin a <= a + 1; mem[ptr[2:0]] <= mem[ptr[2:0]] + a; end
  always @(posedge g1) begin b <= b + a; mem[ptr[2:0] + 3'd1] <= b; end
  always @(posedge g2) begin c <= c ^ b; if (cyc % 40 == 0) $display("g2 cyc=%0d c=%0d", cyc, c); end
  always @(posedge g3 or negedge g3) d <= d + c + 1;
  always @(posedge g4) e <= e + mem[ptr[2:0]];
  always @(a or d) sum <= sum + a + d;
  always @(posedge clk) begin
    if (cyc == 400) begin
      $display("end a=%0d b=%0d c=%0d d=%0d e=%0d sum=%0d m=%0d,%0d,%0d", a, b, c, d, e, sum, mem[0], mem[3], mem[7]);
      $finish;
    end
  end
endmodule
