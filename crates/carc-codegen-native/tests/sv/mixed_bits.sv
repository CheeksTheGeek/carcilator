// bit 0 of q is driven by a continuous assignment, bits 1..3 by non-blocking flops (FPnew pipes)
module top;
  logic clk = 0;
  logic [3:0] cnt = 0;
  logic [0:3] q;
  logic [0:3] r;
  always #5 clk = ~clk;
  always_ff @(posedge clk) cnt <= cnt + 4'd1;
  assign q[0] = cnt[1];
  assign r[3] = ^cnt;
  for (genvar i = 0; i < 3; i++) begin : g
    always_ff @(posedge clk) q[i+1] <= q[i];
    always_ff @(posedge clk) r[i] <= r[i+1] ^ cnt[0];
  end
  wire any_q = |q;
  wire [7:0] both = {q, r};
  always_ff @(posedge clk) if (cnt == 4'd9) $display("t=%0t q=%b r=%b any=%b both=%h", $time, q, r, any_q, both);
  initial begin #200 $finish; end
endmodule
