// `assign #d` is inertial: a re-evaluation before the delay elapses supersedes the update.
module t;
  reg [3:0] a = 1;
  wire [3:0] w;
  assign #2 w = a * 2;
  always @(w) if ($time > 0) $display("[%0t] w=%0d", $time, w);
  initial begin
    #1 a = 2;
    #5 a = 3;
    #1 a = 4;
    #10 $finish;
  end
endmodule
