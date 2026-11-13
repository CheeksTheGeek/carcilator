// v9-bench trick 2 probe: edge-trigger sampling. C906 spends 24% of its LRM-default instructions in `static_eval` (118 G vs
// 4 G two-state) and EH1 asic 38%: every evaluation packs the two planes of every trigger variable
// (`(qv as u8) | ((qx as u8) << 1)`, ~300 of them in C906). 256 independent derived clocks reproduce the shape: the
// sampled values rarely change, the sampling runs every evaluation.
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [7:0] u;                       // never written: X for the whole run (like the E902 debug unit); keeps the design four-state
  reg ux = 0;
  always @(posedge clk) ux <= u[0] & cnt[0];
  reg [31:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 32'd1;
  generate for (genvar i = 0; i < 256; i++) begin : g
    reg c = 0;
    reg [7:0] q = 0;
    always @(posedge clk) if (cnt[11:0] == 12'(i * 13)) c <= ~c;   // a slow derived clock per i
    always @(posedge c) q <= q + 8'd1;
  end endgenerate
  initial begin
    #1000000;
    $display("done %0d %0d", cnt, g[7].q);
    $finish;
  end
endmodule
