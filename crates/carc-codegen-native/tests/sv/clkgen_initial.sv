// The simplest testbench: one `initial` sets the clock and the registers, `always #5 clk = ~clk`
// toggles the clock after its first wait, flops update on the edge. Every flop is a static unit.
module t;
  logic clk;
  int cycle;
  logic [31:0] a, b, c, d;
  logic [31:0] sum;
  initial begin
    clk = 0; cycle = 0;
    a = 32'h7f4a7c15; b = 32'hfe94f82a; c = 32'h7ddf743f; d = 32'hfd29f054;
  end
  always #5 clk = ~clk;
  always @(posedge clk) a <= (b + d) ^ (a << 3);
  always @(posedge clk) b <= (c & a) | (b >> 2);
  always @(posedge clk) c <= (d ^ b) + c;
  always @(posedge clk) d <= (a > c) ? (a - d) : (c ^ d);
  always @(posedge clk) cycle <= cycle + 1;
  always @(posedge clk) if (cycle == 200) begin
    sum = a ^ b ^ c ^ d;
    $display("sum=%h", sum);
    $finish;
  end
endmodule
