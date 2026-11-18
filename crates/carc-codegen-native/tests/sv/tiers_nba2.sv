// lane v10-nba: tier S, non-blocking targets. A hot clocked arm (it reads the hot variable h) assigns h into the COLD registers a (narrow)
// and w (wide, partial) through the NBA shadow: the shadow's unknown plane is set, the checked nb_put must leave tier S. Cold arms
// shift a wide register and a narrow counter (value-only commit in tier S), a second cold register is committed in the same pass.
module tiers_nba2;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  reg [7:0] a = 0, b = 0, c = 0, cn = 0;
  reg [99:0] w = 0, v = 0;
  reg [99:0] sh = 100'd1;
  reg [7:0] h = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  always @(posedge clk) h <= (cnt == 8'd5 || cnt == 8'd6 || cnt == 8'd15) ? 8'bx : cnt;
  always @(posedge clk) begin
    a <= h + 8'd1;
    b <= a ^ cnt;
    w[7:0] <= h;
    // 4-state addition is pessimistic: one unknown bit in w[91:0] makes the whole sum unknown, and the sum feeds back into w[91:8], so
    // without this flush the register stays unknown for good and tier S can never be entered again (the test asks for the re-entry)
    w[99:8] <= (cnt == 8'd10) ? 92'd0 : w[91:0] + 92'd3;
  end
  always @(posedge clk) begin
    sh <= {sh[98:0], sh[99]};
    v <= v + {92'd0, cnt};
    sh[3] <= sh[0];
    c <= a & b;
    cn <= c + cnt;
    c <= cn;
  end
  wire [7:0] u = a ^ b ^ c;
  initial begin
    repeat (30) begin
      @(negedge clk);
      $display("%0d h=%b a=%b b=%b c=%b u=%b w=%h v=%h sh=%h", cnt, h, a, b, c, u, w, v, sh);
    end
    $finish;
  end
endmodule
