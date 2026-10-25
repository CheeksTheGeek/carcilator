// unpacked array slice / compare / reverse-range expansions (V3Slice)
module slice_ops (input logic clk, input logic s, input logic [7:0] i,
                  output logic [7:0] o, output logic eq, output logic ne);
  logic [7:0] a [0:3];
  logic [7:0] r [3:0];
  logic [7:0] big [0:7];
  logic [7:0] sm [0:1];
  logic [7:0] m [0:1][0:2];
  logic [7:0] n [0:1][0:2];
  logic [7:0] t [0:3];
  always_ff @(posedge clk) begin
    a[0] <= i;
    a[1] <= a[0];
    a[2] <= a[1];
    a[3] <= a[2];
    r <= a;            // ascending to descending: reversed elements
    t <= s ? a : r;    // conditional of arrays
    sm <= big[2:3];    // slice select
    n <= m;            // multi-dimensional
    m[0][0] <= i;
  end
  assign eq = (a == r);
  assign ne = (a != t);
  always_comb o = r[1] ^ sm[0] ^ n[1][2] ^ t[3];
  always_ff @(posedge clk) big[0] <= i;
endmodule
