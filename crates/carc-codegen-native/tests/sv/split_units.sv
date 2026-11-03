// Clocked bodies that suspend inside their body (static prefix + event-driven continuation).
// Every continuation writes variables nothing else writes; every output goes through $display.
module top;
  logic clk = 0;
  always #5 clk = ~clk;          // negedges at 10, 20, 30, ...
  int cyc = 0;
  always @(posedge clk) cyc <= cyc + 1;

  // (a) a delay that ends between edges; edges during it are not seen
  int a_n = 0, a_done = 0;
  always @(negedge clk) begin
    if (cyc % 5 == 2) begin
      $display("%0t a: start n=%0d", $time, a_n);
      #23;
      a_done <= a_done + 1;
      $display("%0t a: resumed done=%0d", $time, a_done);
    end else begin
      a_n <= a_n + 1;
    end
  end

  // (b) a delay of exactly two periods: it ends in the time step of a negedge, before the
  // clock generator toggles, so the unit is armed again and sees that edge
  int b_n = 0, b_done = 0;
  always @(negedge clk) begin
    if (cyc % 6 == 1) begin
      $display("%0t b: start", $time);
      #20;
      b_done <= b_done + 1;
      $display("%0t b: resumed done=%0d", $time, b_done);
    end else begin
      b_n <= b_n + 1;
    end
  end

  // (d) two bodies with the same delay on the same edge: resumed in activation order
  int d1 = 0, d2 = 0;
  always @(negedge clk) if (cyc % 9 == 5) begin #7; d1 <= d1 + 1; $display("%0t d1 resumed", $time); end
  always @(negedge clk) if (cyc % 9 == 5) begin #7; d2 <= d2 + 1; $display("%0t d2 resumed", $time); end

  // (e) an event control on something event-driven code writes
  logic go = 0;
  int e_n = 0, e_done = 0;
  initial begin
    #137 go = 1;
    #50 go = 0;
    #170 go = 1;
    #30 go = 0;
  end
  always @(negedge clk) begin
    if (cyc % 11 == 7) begin
      @(posedge go);
      e_done <= e_done + 1;
      $display("%0t e: go seen done=%0d", $time, e_done);
    end else begin
      e_n <= e_n + 1;
    end
  end

  initial begin
    #700;
    $display("%0t end a=%0d/%0d b=%0d/%0d d=%0d,%0d e=%0d/%0d", $time, a_n, a_done, b_n,
             b_done, d1, d2, e_n, e_done);
    $finish;
  end
endmodule
