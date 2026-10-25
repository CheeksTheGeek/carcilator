module bitblast(input logic clk, input logic [15:0] d, output logic [15:0] o);
  logic [15:0] x /* verilator split_var */;
  logic [15:0] y;
  always_comb begin
    x[3:0] = d[3:0];
    x[7:4] = d[7:4] ^ 4'hf;
    x[15:8] = d[15:8];
    y[7:0] = x[7:0];
    y[15:8] = x[15:8];
  end
  assign o = y;
endmodule
