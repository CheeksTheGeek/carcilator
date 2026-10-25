module sub #(parameter W = 4) (input logic [W-1:0] a, output logic [W-1:0] y);
  assign y = ~a;
endmodule
module top (input logic [7:0] i8, input logic [3:0] i4, output logic [3:0] o4, output logic [7:0] o8, output logic [7:0] p8);
  sub #(.W(4)) u0 (.a(i8), .y(o4));   // 8 -> 4 truncation
  sub #(.W(8)) u1 (.a({4'b0, i4}), .y(p8));
  logic [3:0] t4;
  sub #(.W(4)) u2 (.a(i4), .y(t4));
  assign o8 = {4'b0, t4};
endmodule
