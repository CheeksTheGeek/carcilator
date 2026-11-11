// A two-state design with a four-state net (the `===` of a tri-state conditional): its clusters have a fast branch that can leave for the
// four-state body but no split two-plane variable, so the any-changed flag `xf` of lane v8-xfwd does not exist there (Verilator's
// t_tri_cond_eqcase_with_1 failed to build when it was named anyway).
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  wire a;
  assign a = 1 === (clk ? 1 : 1'bz);
  integer n = 0;
  always @(posedge clk) begin
    n <= n + 1;
    $display("n=%0d a=%b", n, a);
    if (n == 6) $finish;
  end
endmodule
