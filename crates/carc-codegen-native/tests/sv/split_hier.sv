// The split units inside an instance of a hierarchy (the flattened plan, hier.rs emitter).
module child (input logic clk, input int cyc, output int n, output int done);
  initial begin n = 0; done = 0; end
  always @(negedge clk) begin
    if (cyc % 6 == 2) begin
      $display("%0t child: start n=%0d", $time, n);
      #23;
      done <= done + 1;
      $display("%0t child: resumed done=%0d", $time, done);
    end else begin
      n <= n + 1;
    end
  end
endmodule

module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  always @(posedge clk) cyc <= cyc + 1;
  int n, done;
  child c (.clk(clk), .cyc(cyc), .n(n), .done(done));
  int m = 0, mdone = 0;
  always @(negedge clk) begin
    if (cyc % 4 == 3) begin
      $display("%0t top: start", $time);
      #20;
      mdone <= mdone + 1;
      $display("%0t top: resumed mdone=%0d", $time, mdone);
    end else begin
      m <= m + 1;
    end
  end
  initial begin
    #400 $display("end n=%0d done=%0d m=%0d mdone=%0d", n, done, m, mdone);
    $finish;
  end
endmodule
