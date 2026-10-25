module t(input logic [7:0] a, b, input logic signed [7:0] sa, sb, input logic [31:0] w, input logic c, d, input logic [64:0] x65,
         output logic [7:0] y0, y1, y2, y3, y4, y5, y6, y7, output logic [15:0] y8, output logic o0, o1, o2, o3, o4, o5, o6, o7, o8, o9,
         output logic signed [15:0] ys0, output logic [64:0] y65);
  assign y0 = a & 8'hff | 8'h00;
  assign y1 = a ^ a;
  assign y2 = ~~a;
  assign y3 = -(-a);
  assign y4 = a - a;
  assign y5 = (a << 3) >> 3;
  assign y6 = c ? a : a;
  assign y7 = (c ? 8'd1 : 8'd1) + (a * 8'd8);
  assign y8 = {8'h00, a} | {a, 8'h00};
  assign o0 = &8'hff;
  assign o1 = |8'h00;
  assign o2 = ^8'b1011_0000;
  assign o3 = a < 8'd0;
  assign o4 = a >= 8'd0;
  assign o5 = sa < sa;
  assign o6 = (a == b) == 1'b1;
  assign o7 = !(a != b);
  assign o8 = (c && 1'b1) || (d && 1'b0);
  assign o9 = c & ~c | d ^ d;
  assign ys0 = {{8{sa[7]}}, sa} + 16'sd0;
  assign y65 = x65 / 65'd1 + (x65 % 65'd1) + (65'd1 << 65'd64);
endmodule
