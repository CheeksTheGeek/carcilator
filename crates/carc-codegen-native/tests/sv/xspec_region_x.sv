// A combinational cluster whose outputs sit in a contiguous block and whose only change is X becoming 0: the value
// planes are equal, so the block compare is zero, and the readers are woken by the unknown plane alone (the X-clear
// epilogue of the cluster's fast branch, or the compare of the unknown plane). The marks must not be gated on the block
// compare (lane v8-xport: EL2 cluster 369 spun forever when they were).
module tb;
  reg clk = 0;
  reg [7:0] r;                 // unknown until the first edge, then 0
  reg [7:0] s;
  wire [7:0] w = r & 8'h0f;    // outputs of one cluster
  wire [7:0] w2 = s | 8'h00;
  wire [7:0] y = w ^ w2;       // readers in other clusters
  wire [7:0] z = w + 8'd0;
  reg [7:0] q, q2;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    r <= 8'h00;
    s <= 8'h00;
    q <= y;
    q2 <= z;
  end
  initial begin
    repeat (6) begin
      #10 $display("t=%0t r=%b w=%b y=%b z=%b q=%b q2=%b", $time, r, w, y, z, q, q2);
    end
    $finish;
  end
endmodule
