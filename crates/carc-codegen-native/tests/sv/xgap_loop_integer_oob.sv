// Negative control of `xgap_loop_integer`: an `integer` counter that can be read before any write (X index), and one read after
// its loop (one past the array), must still read X (LRM 7.4.6 / 11.5.1), so the unit must not take a fast body that reads a known
// element. Equal to the interpreter, with X in the output.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] a [0:3];
  reg [3:0] n1, n2, n3;
  reg [1:0] sel;
  integer cyc = 0;
  always_comb begin
    integer j;
    n1 = a[j];
  end
  always_comb begin
    integer k;
    for (k = 0; k < 4; k = k + 1) ;
    n2 = a[k];
  end
  always_comb begin
    integer m;
    n3 = 4'd0;
    if (sel[0]) m = 1;
    n3 = a[m];
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    sel <= sel + 2'd1;
    a[0] <= a[0] + 4'd1;
    a[1] <= a[1] ^ 4'd5;
    a[2] <= a[2] + 4'd7;
    a[3] <= a[3] + 4'd2;
    if (cyc < 12) $display("%0d n1=%b n2=%b n3=%b", cyc, n1, n2, n3);
    if (cyc == 12) $finish;
  end
  initial begin a[0] = 4'd1; a[1] = 4'd2; a[2] = 4'd3; a[3] = 4'd9; sel = 0; end
endmodule
