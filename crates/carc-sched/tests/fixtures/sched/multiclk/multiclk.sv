module multiclk(input clk1, input clk2, input [3:0] d, output reg [3:0] q1, output reg [3:0] q2, output [3:0] y);
  always_ff @(posedge clk1) q1 <= d;
  always_ff @(negedge clk2) q2 <= q1;
  assign y = q1 | q2;
endmodule
