// Wider than 64 and 128 bits: X in one limb, partial writes, comparisons and shifts.
module tb;
  reg clk = 0;
  reg rst_n = 0;
  reg [99:0] w;
  reg [199:0] ww;
  reg [99:0] w2;
  reg [199:0] ww2;
  reg c1;
  reg [7:0] pick;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (!rst_n) begin
      w <= 100'd5;
      ww[63:0] <= 64'd7;
    end else begin
      w <= {w[98:0], w[99]} + 100'd1;
      ww[127:64] <= {w[63:0], 64'd0} >> 3;
    end
  end
  always @(posedge clk) begin
    w2 <= w ^ 100'h1;
    ww2 <= ww + 200'd1;
    c1 <= (ww == 200'd7);
    pick <= ww[70 +: 8];
  end
  initial begin
    #12 rst_n = 1;
    repeat (5) begin
      #10 $display("t=%0t w=%h ww=%h w2=%h c1=%b pick=%b", $time, w, ww, w2, c1, pick);
    end
    $finish;
  end
endmodule
