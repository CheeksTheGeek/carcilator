// Clocking block regions: #1step input in Preponed, #0 input in Observed, #0 output in Re-NBA,
// skewed output in Postponed + delay, and the event of the clocking block.
module t;
  bit clk = 0;
  int cyc = 0;
  always #5 clk = ~clk;
  always @(negedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 4) begin
      $write("*-* All Finished *-*\n");
      $finish;
    end
  end

  logic genclk = 0, a = 0, b = 1, c = 0, x = 0, y, z = 0;
  always @(edge clk) genclk = clk;
  always @(posedge genclk) $display("[%0t] posedge", $time);

  clocking cb @(posedge genclk);
    input #0 a, y;
    input #1step b;
    output #0 x;
    output #2 z;
  endclocking

  always @(posedge genclk) a = ~a;
  always @cb $display("[%0t] cb.a=%b", $time, cb.a);
  always @cb $display("[%0t] cb.b=%b", $time, cb.b);
  always @cb.y $display("[%0t] cb.y=%b", $time, cb.y);

  always @cb.a b = x;
  always @b begin
    $display("[%0t] b=%b", $time, b);
    if (b == 0) genclk = ~genclk;
  end

  always @(posedge genclk) c <= ~c;
  always @c $display("[%0t] c<=%b", $time, c);

  always @(posedge genclk) cb.x <= ~x;
  always @x $display("[%0t] x<=%b", $time, x);

  always @x y = x;
  always @y begin
    $display("[%0t] y=%b", $time, y);
    if (y == 1) genclk = ~genclk;
  end

  always @(posedge genclk) cb.z <= ~z;
  always @z $display("[%0t] z<=%b", $time, z);

  always @(posedge genclk) $strobe("[%0t] %b %b %b %b %b %b", $time, a, b, c, x, y, z);
endmodule
