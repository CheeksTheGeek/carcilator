// LRM 11.3.5 / 11.4.7: && and || short-circuit: the right operand is not evaluated when the left decides the result.
module t;
  class C; int x = 5; endclass
  C h;
  int n;
  initial begin
    h = null;
    if (h != null && h.x == 5) n = 1; else n = 2;
    if (n == 2) $display("PASS 11.3.5-and-short-circuit-null-guard"); else $display("FAIL 11.3.5-and-short-circuit-null-guard");
    if (h == null || h.x == 5) n = 3; else n = 4;
    if (n == 3) $display("PASS 11.3.5-or-short-circuit-null-guard"); else $display("FAIL 11.3.5-or-short-circuit-null-guard");
    $finish;
  end
endmodule
