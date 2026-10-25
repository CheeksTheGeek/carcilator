module comb_init(input logic clk, input logic [3:0] a, output logic [3:0] o, output logic [3:0] k, output logic [3:0] c);
  logic [3:0] r;
  assign k = 4'h5;
  always_comb c = 4'ha;
  assign o = a ^ r;
  always_ff @(posedge clk) r <= a;
endmodule
