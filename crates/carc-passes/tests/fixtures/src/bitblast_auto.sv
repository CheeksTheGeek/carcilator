module bitblast_auto(input logic clk, input logic [7:0] a, input logic [7:0] b,
                     output logic [7:0] o, output logic [7:0] p, output logic [7:0] r,
                     output logic [7:0] s);
  logic [7:0] x /* verilator split_var */;
  logic [7:0] w /* verilator split_var */;
  logic [7:0] q /* verilator split_var */;
  logic [7:0] z;
  always_comb begin
    x[3:0] = a[3:0];
    x[7:4] = b[7:4];
    x = x ^ b;
    w[3:0] = a[3:0];
    w[7:4] = b[3:0];
    w = 8'h5a;
    z[3:0] = a[3:0];
    z[7:4] = b[7:4];
  end
  always_ff @(posedge clk) begin
    q[3:0] <= a[3:0];
    q[7:4] <= b[7:4];
  end
  assign o = {x[3:0], x[7:4]};
  assign p = {z[7:4], z[3:0]};
  assign r = {w[3:0], w[7:4]};
  assign s = {q[3:0], q[7:4]};
endmodule
