// A ripple chain: `c[i+1] = g[i] | (p[i] & (c[i:0] == 0))` reads the vector it writes. A guarded copy of
// `c` (`p[i] ? c : 0`) would make every bit depend on all bits of `c`, a loop the bit-precise schedule
// does not have, so the rewrite must leave it alone (and the design must stay on the static path).
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [15:0] p = 16'h0ff0, g = 16'h0001;
  reg [7:0] n = 0;
  logic [16:0] c;
  genvar i;
  assign c[0] = 1'b0;
  generate for (i = 0; i < 16; i++) begin : r
    assign c[i+1] = g[i] | (p[i] & (c[i:0] == 0));
  end endgenerate
  always @(posedge clk) begin
    n <= n + 1;
    p <= {p[14:0], p[15]} ^ {8'b0, n};
    g <= {g[14:0], g[15] ^ n[0]};
    if (n == 8'd100) begin
      $display("c=%h p=%h g=%h", c, p, g);
      $finish;
    end
  end
endmodule
