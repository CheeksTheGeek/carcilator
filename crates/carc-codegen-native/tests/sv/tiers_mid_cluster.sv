// tier S, hot cluster exactness: a plane unit stores X into the cold wire c1 (it reads the hot wire h), and units that follow in the
// same cluster read c1: the one that masks the X (c3) must see the unknown bit (and mask it), the one that does not (c2) must
// produce X, the one that reads known inputs only (k) stays known.
module tiers_mid_cluster;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  wire [7:0] h = (cnt == 8'd6 || cnt == 8'd7 || cnt == 8'd13) ? 8'bx : cnt;
  wire [7:0] en = 8'hff;
  wire [7:0] c1 = h & en;
  wire [7:0] c2 = c1 + 8'd1;
  wire [7:0] c3 = c1 & 8'h00;
  wire [7:0] k = cnt ^ 8'h55;
  wire [7:0] m = c2 ^ k;
  initial begin
    repeat (28) begin
      @(negedge clk);
      $display("%0d h=%b c1=%b c2=%b c3=%b k=%b m=%b", cnt, h, c1, c2, c3, k, m);
    end
    $finish;
  end
endmodule
