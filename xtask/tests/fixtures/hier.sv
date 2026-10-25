module sub #(parameter W = 4) (input logic [W-1:0] a, input logic signed [W-1:0] b, output logic [W:0] s, output logic lt);
  assign s = {1'b0, a} + {b[W-1], b};
  assign lt = b < $signed(a);
endmodule
module top(input logic clk, input logic [1:0] sel, input logic [7:0] x, output logic [8:0] y, output logic [3:0] z);
  logic [8:0] s8;
  logic l8;
  logic [4:0] s4;
  logic l4;
  sub #(.W(8)) u8(.a(x), .b(x), .s(s8), .lt(l8));
  sub #(.W(4)) u4(.a(x[3:0]), .b(x[7:4]), .s(s4), .lt(l4));
  always_comb begin
    case (sel)
      2'd0: y = s8;
      2'd1: y = {4'b0, s4};
      2'd2: y = l8 ? 9'h1ff : 9'h0;
      default: y = ~s8;
    endcase
  end
  always_ff @(posedge clk) z <= l4 ? x[3:0] : x[7:4] >> 1;
endmodule
