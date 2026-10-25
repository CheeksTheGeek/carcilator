module repl(input clk, input [7:0] a, output [7:0] y, output reg [7:0] q);
  wire [7:0] w = q ^ a;
  assign y = w + 8'd1;
  always_ff @(posedge clk) q <= q + a;
endmodule
