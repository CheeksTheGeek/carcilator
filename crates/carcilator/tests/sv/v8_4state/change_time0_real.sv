// LRM 9.4.2: `always @(x)` waits for a change. A change an `initial` block makes at time 0 counts
// (the process is already waiting); a variable that keeps its initial value never fires.
module t;
  logic clk = 0;
  int n = 0, same = 0, m = 0;
  int k = 5;
  always @(clk) n++;
  always @(k) same++;
  always @(k or clk) m++;
  initial clk = 1;
  initial begin
    #1;
    $display("n=%0d same=%0d m=%0d", n, same, m);
    k = 6;
    #1;
    $display("n=%0d same=%0d m=%0d", n, same, m);
    $finish;
  end
endmodule
