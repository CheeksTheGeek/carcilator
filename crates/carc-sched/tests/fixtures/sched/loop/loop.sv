module loop(input [1:0] i, output [1:0] o);
  wire [1:0] w;
  assign w[0] = i[0] & w[1];
  assign w[1] = i[1] | w[0];
  assign o = w;
endmodule
