// lane v10-local: a cold variable that goes unknown demotes exactly the twins that depend on it, transitively, and they are
// promoted again when the unknown bit leaves. `h` is the only hot variable (region `hot:h`): X comes and goes on it every 8 cycles.
// `a` -> `b` -> `c` is a combinational chain of cold wires (transitive demotion), `q` a cold register fed by `b` (an arm that reads a
// demoted wire, and a commit of an unknown value), `r` a register fed by `q` (X arrives one cycle later: an arm that was promoted
// at its dispatch and must be demoted when `q` turns unknown), `u` -> `v` an unrelated chain that never sees an X.
module tiers_local;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  wire [7:0] h = cnt[3] ? 8'bx : cnt;
  wire [7:0] a = h ^ 8'h5a;
  wire [7:0] b = a + 8'd7;
  wire [7:0] c = b & {cnt[0], 7'h7f};
  reg [7:0] q = 0;
  always @(posedge clk) q <= b;
  reg [7:0] r = 0;
  always @(posedge clk) r <= q + 8'd1;
  wire [7:0] u = cnt * 8'd3;
  wire [7:0] v = u + {cnt[1:0], 6'd0};
  initial begin
    repeat (48) begin
      @(negedge clk);
      $display("%0d h=%b a=%b b=%b c=%b q=%b r=%b u=%b v=%b", cnt, h, a, b, c, q, r, u, v);
    end
    $finish;
  end
endmodule
