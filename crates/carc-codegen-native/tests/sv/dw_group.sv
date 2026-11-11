// Twelve small combinational cones on separate registers, so that a dirty word holds many clusters,
// some dirtied by an earlier cluster of the same word and some by a later one (lane v8-front).
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] r [0:11];
  logic [7:0] y [0:11];
  logic [7:0] z [0:11];
  genvar i;
  generate
    for (i = 0; i < 12; i++) begin : g
      initial r[i] = i * 7;
      always_ff @(posedge clk) r[i] <= r[i] + (i % 3 == 0 ? 8'd1 : 8'd3) + (i[0] ? y[(i + 5) % 12] : 8'd0);
      always_comb y[i] = (r[i] * 8'd5) ^ (r[(i + 1) % 12] >> (i % 4));
      always_comb z[i] = y[i] + (i == 0 ? 8'd0 : z[i - 1 < 0 ? 0 : i - 1]);
    end
  endgenerate
  int n = 0;
  always_ff @(posedge clk) begin
    n <= n + 1;
    if (n == 40) begin
      $display("z %0d %0d %0d %0d %0d", z[0], z[3], z[7], z[11], y[5]);
      $finish;
    end
  end
endmodule
