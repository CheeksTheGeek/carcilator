// unpacked array slice / whole-array assignments
module slice_t (input logic clk, input logic [7:0] i, output logic [7:0] o, output logic [7:0] o2);
  logic [7:0] a [0:3];
  logic [7:0] b [0:3];
  logic [7:0] c [0:3][0:1];
  logic [7:0] d [0:3][0:1];
  always_ff @(posedge clk) begin
    a[0] <= i;
    a[1] <= a[0];
    a[2] <= a[1];
    a[3] <= a[2];
    b <= a;
    d <= c;
    c[0][0] <= i;
    c[1][1] <= i;
  end
  always_comb begin
    o = b[3] ^ d[1][1];
  end
  logic [7:0] e [0:3];
  assign e = b;
  assign o2 = e[2];
endmodule
