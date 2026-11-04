// Two always_comb blocks through two arrays that oscillate once `go` (a clocked register) is set:
// the loop has no fixed point, so the iteration must stop at the converge limit, not hang.
module t;
  reg clk = 0;
  reg go = 0;
  integer cyc = 0;
  logic [3:0] a [0:1];
  logic [3:0] b [0:1];
  always_comb a[0] = go ? ~b[0] : 4'd0;
  always_comb b[0] = a[0];
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 2) go <= 1;
    if (cyc == 6) begin
      $display("not reached %h", a[0]);
      $finish;
    end
  end
endmodule
