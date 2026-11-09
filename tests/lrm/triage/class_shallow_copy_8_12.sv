// LRM 8.12: "new obj" makes a shallow copy of obj.
module t;
  class C; int x; endclass
  C o1, o2;
  initial begin
    o1 = new; o1.x = 42;
    o2 = new o1;
    o1.x = 5;
    if (o2.x == 42) $display("PASS 8.12-shallow-copy"); else $display("FAIL 8.12-shallow-copy %0d", o2.x);
    $finish;
  end
endmodule
