module t(input logic [31:0] a, input logic [32:0] b, output logic [31:0] y, output logic [32:0] z, output logic o1);
  localparam int P = 3 + 4 * 2;
  assign y = a + (32'd5 - 32'd2) + P;
  assign z = b & 33'h1_ffff_ffff;
  assign o1 = (a == a) ? 1'b1 : 1'b0;
endmodule
