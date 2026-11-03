// An edge-triggered body that waits for an event inside its body misses the clock edges meanwhile.
// It is armed again when the event arrives; here the event is made by an NBA in the step of a
// clock edge, so the edge of that step precedes the arming and is not seen (Verilator;
// carc-interp runs the body once more, comparing against the value at the start of the activation).
// The expected output is Verilator's (split_rearm.expected).
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  always @(posedge clk) cyc <= cyc + 1;
  logic ack = 0;
  int n = 0, done = 0;
  always @(negedge clk) ack <= (cyc % 7 == 4);
  always @(negedge clk) begin
    if (cyc % 7 == 3) begin
      $display("%0t wait ack cyc=%0d", $time, cyc);
      @(posedge ack);
      done <= done + 1;
      $display("%0t ack seen done=%0d", $time, done);
    end else begin
      n <= n + 1;
      $display("%0t else cyc=%0d n=%0d", $time, cyc, n);
    end
  end

  // A delay of half a period on both edges: it ends in the step of the next edge, after the clock
  // generator toggled (it queued its timer earlier), so the edge is not seen by the re-armed body.
  int f_n = 0, f_done = 0;
  always @(posedge clk or negedge clk) begin
    if (cyc % 4 == 1 && clk) begin
      #5;
      f_done <= f_done + 1;
      $display("%0t f resumed clk=%b done=%0d", $time, clk, f_done);
    end else begin
      f_n <= f_n + 1;
    end
  end

  // A body that always ends in a short delay: every posedge is seen again once the delay is over
  // (the first sample after the re-arm must not be judged against a stale value).
  int g = 0;
  always @(posedge clk) begin
    $display("%0t g=%0d clk=%b", $time, g, clk);
    g <= g + 1;
    #1;
  end

  initial begin #303 $display("end n=%0d done=%0d f=%0d/%0d", n, done, f_n, f_done); $finish; end
endmodule
