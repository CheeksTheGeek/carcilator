module ico(input clk, input [7:0] a, input [7:0] b, output [7:0] s, output reg [7:0] r);
  wire [7:0] x = a ^ b;
  assign s = x + a;
  always_ff @(posedge clk) r <= s & b;
endmodule
