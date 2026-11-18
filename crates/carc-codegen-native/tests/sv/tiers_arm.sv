// tier S, hot clocked arms: the units of one clocked block (blocking assignments). A plane unit stores X into the cold variable c1
// (it reads the hot variable h), and units that follow in the same arm read c1: the one that masks the X (c3) must see the unknown
// bit (and mask it), the one that does not (c2) must produce X, the one that reads known inputs only (k) stays known.
module tiers_arm;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  reg [7:0] h = 0, c1 = 0, c2 = 0, c3 = 0, k = 0, m = 0, e = 0;
  reg [7:0] r = 0, q = 0;
  always @(posedge clk) h <= (cnt == 8'd6 || cnt == 8'd7 || cnt == 8'd13) ? 8'bx : cnt;
  always @(posedge clk) begin
    c1 = h & 8'hff;
    c2 = c1 + 8'd1;
    c3 = c1 & 8'h00;
    k = cnt ^ 8'h55;
    m = c2 ^ k;
    e = (cnt[0] ? c3 : k) + m;
    r <= c1;
    q <= r + 8'd1;
  end
  initial begin
    repeat (28) begin
      @(negedge clk);
      $display("%0d h=%b c1=%b c2=%b c3=%b k=%b m=%b e=%b r=%b q=%b", cnt, h, c1, c2, c3, k, m, e, r, q);
    end
    $finish;
  end
endmodule
