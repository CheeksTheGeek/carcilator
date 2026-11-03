// A clock reaching its flops through chains of continuous-assignment copies (`assign c2 = c1;`, the
// gate cells of the XuanTie cores): every copy is the same signal at the sampling points, so the
// edges of c1..c4 are one trigger on clk, and the result must equal the interpreter.
module t;
  reg clk = 0;
  wire c1, c2, c3, c4;
  assign c1 = clk;
  assign c2 = c1;
  assign c3 = clk;
  assign c4 = c3;
  reg [7:0] a = 0, b = 0, c = 0, d = 0;
  reg [31:0] sum = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  always @(posedge c1) a <= a + 8'd3;
  always @(posedge c2) b <= b + a;
  always @(posedge c3) c <= c ^ b;
  always @(posedge c4) d <= d + c + a;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    sum <= sum * 31 + {8'b0, a, b, c} + {24'b0, d};
    if (cyc == 30) begin
      $display("sum=%h d=%h", sum, d);
      $finish;
    end
  end
endmodule
