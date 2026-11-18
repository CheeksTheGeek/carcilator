// tier S: an out-of-range read and a division by zero make X in cold wires, and it goes away again
module tiers_oob_div;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  reg [7:0] mem [0:3];
  integer i;
  initial for (i = 0; i < 4; i = i + 1) mem[i] = 8'd10 + i;
  wire [7:0] o = mem[cnt[2:0]];
  wire [7:0] q = 8'd100 / {6'd0, cnt[1:0]};
  wire [7:0] m = o + q;
  initial begin
    repeat (24) begin
      @(negedge clk);
      $display("%0d o=%b q=%b m=%b", cnt, o, q, m);
    end
    $finish;
  end
endmodule
