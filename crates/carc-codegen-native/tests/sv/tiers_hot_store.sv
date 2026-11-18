// tier S: a hot cluster (it reads the hot wire h) stores X into the cold wires c, d, and the X goes away again (re-entry)
module tiers_hot_store;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  wire [7:0] h = (cnt == 8'd5 || cnt == 8'd9) ? 8'bx : cnt;
  wire [7:0] c = h + 8'd1;
  wire [7:0] d = c ^ 8'h0f;
  initial begin
    repeat (24) begin
      @(negedge clk);
      $display("%0d h=%b c=%b d=%b", cnt, h, c, d);
    end
    $finish;
  end
endmodule
