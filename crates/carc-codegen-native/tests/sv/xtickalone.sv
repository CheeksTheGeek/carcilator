// Lane v9-tick: a clock generator alone (blocking toggle) and the NBA form beside it; static units on the edges.
module xtickalone;
  reg clk = 0;
  reg nclk = 0;
  integer pe = 0, ne = 0, ns = 0;
  reg [3:0] sh = 0;
  always #5 clk = !clk;
  always #7 nclk <= !nclk;
  always @(posedge clk) begin pe <= pe + 1; sh <= {sh[2:0], nclk}; end
  always @(negedge clk) ne <= ne + 1;
  always @(posedge nclk) ns <= ns + 1;
  wire [3:0] mix = sh ^ {4{clk}};
  initial begin
    #203;
    $display("pe=%0d ne=%0d ns=%0d sh=%b mix=%b", pe, ne, ns, sh, mix);
    $finish;
  end
endmodule
