module leaf #(parameter int W = 4, parameter int INC = 1) (input logic clk, input logic [W-1:0] d, output logic [W-1:0] q);
  always_ff @(posedge clk) q <= d + INC[W-1:0];
endmodule
module mid #(parameter int N = 2) (input logic clk, input logic [7:0] d, output logic [7:0] q);
  logic [7:0] t;
  leaf #(.W(8), .INC(N)) u0 (.clk(clk), .d(d), .q(t));
  leaf #(.W(8)) u1 (.clk(clk), .d(t), .q(q));
endmodule
module top(input logic clk, input logic [7:0] d, output logic [7:0] q, output logic [3:0] q4);
  mid #(.N(3)) m (.clk(clk), .d(d), .q(q));
  leaf u2 (.clk(clk), .d(d[3:0]), .q(q4));
endmodule
