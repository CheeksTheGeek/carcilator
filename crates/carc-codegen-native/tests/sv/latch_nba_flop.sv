// BlackParrot's half-cycle latches (bsg_dlatch): `always_latch if (en) q <= d;` with a NON-BLOCKING
// assignment, read by a flop whose clock edge is the same edge that opens the latch (the latch enable
// `nclk = ~clk` and the flop's `posedge nclk`). IEEE 1800-2023 4.5/4.6: the flop's block and the latch's
// block both run in the Active region of the edge; the latch's `<=` commits in the NBA region, so the
// flop samples the value from BEFORE the edge. Verilator executes the `<=` of a combinational process as
// a blocking assignment (COMBDLY) and the flop sees the new value: one cycle earlier.
module t;
  reg clk = 0;
  reg [7:0] d = 0;
  wire nclk = ~clk;
  reg [7:0] lat;
  reg [7:0] q = 8'hff;
  always_latch if (nclk) lat <= d;
  always @(posedge nclk) q <= lat;
  always #5 clk = ~clk;
  always @(posedge clk) d <= d + 1;
  initial begin
    #1;
    repeat (6) begin
      #10 $display("t=%0t d=%0d lat=%0d q=%0d", $time, d, lat, q);
    end
    $finish;
  end
endmodule
