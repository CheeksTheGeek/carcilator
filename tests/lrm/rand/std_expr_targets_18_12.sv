// LRM 18.12: std::randomize arguments may be any lvalue (a class member, an array element); the
// with-block constrains them by the same expressions.
module t;
  class O; int x; int y; endclass
  O obj = new;
  int a, ok;
  bit [62:0] arr[4];
  initial begin
    int bad = 0;
    repeat (30) begin
      ok = std::randomize(a, obj.x) with { a > 10; a < 20; obj.x > a; obj.x < a + 5; };
      if (ok != 1 || !(a > 10 && a < 20 && obj.x > a && obj.x < a + 5)) bad++;
    end
    foreach (arr[i]) begin
      ok = std::randomize(arr[i]) with { arr[i] >= 63'd50; arr[i] < 63'd100; };
      if (ok != 1 || arr[i] < 63'd50 || arr[i] >= 63'd100) bad++;
    end
    if (bad == 0) $display("PASS 18.12-expr-targets"); else $display("FAIL 18.12-expr-targets bad=%0d", bad);
    $finish;
  end
endmodule
