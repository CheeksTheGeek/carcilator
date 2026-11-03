// Trigger sources that static code moves (a divider, gated and xor-derived clocks, a source with
// both edges used) and one an `initial` block drives (an asynchronous reset): the sampling visits
// the sources whose value changed, and the result equals the interpreter's.
module t;
  reg clk = 0;
  reg rst_n = 0;
  reg [3:0] en = 0;
  reg div = 0;
  reg [31:0] lfsr = 32'h1badf00d;
  wire g1 = clk & en[0];
  wire g2 = g1 ^ en[1];
  wire g3 = div | en[2];
  reg [31:0] a = 0, b = 0, c = 0, d = 0, e = 0, f = 0;
  reg [31:0] sum = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  initial begin
    #23 rst_n = 1;
    #100 rst_n = 0;
    #17 rst_n = 1;
  end
  always @(posedge clk) begin
    div <= ~div;
    en <= lfsr[3:0];
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    cyc <= cyc + 1;
  end
  always @(posedge g1) a <= a + 1;
  always @(posedge g2 or negedge g2) b <= b + 3;
  always @(posedge div) c <= c + a;
  always @(negedge div) d <= d + b + 1;
  always @(posedge g3) e <= e ^ {lfsr[15:0], lfsr[31:16]};
  always @(posedge clk or negedge rst_n)
    if (!rst_n) f <= 0;
    else f <= f + c;
  always @(posedge clk) begin
    sum <= sum * 33 + a + b + c + d + e + f;
    if (cyc % 25 == 0) $display("cyc=%0d sum=%h a=%0d b=%0d", cyc, sum, a, b);
    if (cyc == 300) begin
      $display("sum=%h f=%0d", sum, f);
      $finish;
    end
  end
endmodule
