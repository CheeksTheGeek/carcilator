module blocknba(input clk, input [3:0] d, output reg [3:0] a, output reg [3:0] b);
  reg [3:0] t;
  always @(posedge clk) begin t = d + 4'd1; a <= t; end
  always @(posedge clk) b <= a;
endmodule
