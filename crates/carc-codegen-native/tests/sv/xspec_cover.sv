// Variables assembled from constant-position part writes in straight-line bodies of one cluster (LRM 6.8: they start X):
// the pieces together cover every bit, so the fast branch stores them whole (lane v8-xport, no per-store X-clear check).
module tb;
  reg clk = 0;
  reg [7:0] a = 8'h5a, b = 8'h33;
  reg [7:0] x, y, z;
  always #5 clk = ~clk;
  always @(posedge clk) begin a <= a + 8'd3; b <= b ^ a; end
  always @* begin x[3:0] = a[3:0]; x[7:4] = b[7:4]; end
  always @* begin y[3:0] = a[3:0] ^ b[3:0]; y[7:4] = x[7:4]; end
  always @* begin if (a[0]) z[3:0] = a[7:4]; else z[3:0] = b[3:0]; z[7:4] = y[3:0]; end
  initial begin repeat (6) #10 $display("%b %b %b", x, y, z); $finish; end
endmodule
