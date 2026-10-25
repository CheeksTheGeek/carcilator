// $sampled/$past/$rose/$fell/$stable/$changed in a clocked procedure read values from the
// preponed region (before any NBA of the time step) and a pipeline updated on the clock.
module t;
  logic clk = 0;
  int cyc = 0;
  logic [3:0] d = 0;
  logic [3:0] e = 4'd5;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    d <= d + 1;
    if (cyc == 3) e <= 4'd9;
    $display("[%0t] cyc=%0d d=%0d past=%0d past2=%0d rose=%b fell=%b stab=%b chg=%b samp=%0d", $time,
             cyc, d, $past(d), $past(d, 2), $rose(d[0]), $fell(d[0]), $stable(d), $changed(d),
             $sampled(d));
    $display("   e=%0d past(e)=%0d stable(e)=%b", e, $past(e), $stable(e));
    if (cyc == 6) $finish;
  end
endmodule
