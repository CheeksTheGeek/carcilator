// tier S re-entry: X comes and goes many times on a hot wire that feeds a registered cold wire and a chain of cold wires, so
// tier S is left (deopt) and entered again (hot bits set, then rebuilt from the planes) over and over
module tiers_reenter;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  wire [7:0] h = (cnt[2:0] == 3'd5) ? 8'bx : cnt;
  reg [7:0] q = 0;
  always @(posedge clk) q <= h + 8'd3;
  wire [7:0] a = q ^ 8'h0f;
  wire [7:0] b = a + h;
  initial begin
    repeat (40) begin
      @(negedge clk);
      $display("%0d h=%b q=%b a=%b b=%b", cnt, h, q, a, b);
    end
    $finish;
  end
endmodule
