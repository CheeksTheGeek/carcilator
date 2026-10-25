module t(input logic [7:0] a, b, c, input logic [63:0] w, input logic p, q, r, output logic o1, o2, o3, o4, o5, o6, o7);
  assign o1 = (a[0] & b[0]) | (a[0] & c[0]);
  assign o2 = a[0] & a[1] & a[2] & a[3];
  assign o3 = a[0] | a[1] | ~a[0];
  assign o4 = a[0] ^ a[1] ^ a[0] ^ b[3];
  assign o5 = (a == 8'h5a) & (b[1] & b[2]);
  assign o6 = ^(a & 8'h0f) ^ b[7] ^ p;
  assign o7 = w[0] & w[1] & w[63] & ~w[2] & (p & q & r & p);
endmodule
