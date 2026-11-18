// tier S: an NBA commit of X into a cold register (through the shadow), then known again
module tiers_nba;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  reg [7:0] r = 0;
  reg [7:0] q = 0;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    r <= (cnt == 8'd4 || cnt == 8'd11) ? 8'bx : cnt;
    q <= r + 8'd1;
  end
  wire [7:0] u = q ^ r;
  initial begin
    repeat (24) begin
      @(negedge clk);
      $display("%0d r=%b q=%b u=%b", cnt, r, q, u);
    end
    $finish;
  end
endmodule
