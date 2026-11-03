// An always @(a) that is purely combinational runs at time 0 (V3Active m_canBeComb);
// one that reads a variable outside its sensitivity list first, or writes non-blockingly, waits
// for a change (LRM 9.4.2).
module t;
  logic [3:0] a = 4'd3;
  logic [3:0] y, z;
  int n, m;
  always @(a) y = a + 4'd1;
  always @(a) n = n + 1;
  always @(a) z <= a;
  always @(a or n) m = a + 1;
  initial begin
    #1 $display("y=%0d n=%0d z=%0d m=%0d", y, n, z, m);
    $finish;
  end
endmodule
