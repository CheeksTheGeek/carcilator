// LRM 18.17.7: a production declared with a return type yields the value of its `return`,
// which a code block of the rule reads by the production's name (v, or v[1], v[2] when the rule
// names the production more than once).
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  int r1 = 0, r2 = 0, r3 = 0, r4 = 0, r5 = 0;
  initial begin
    randsequence (main)
      main : v { r1 = v; };
      int v : { return 5; };
    endsequence
    randsequence (main)
      main : a a { r2 = a[1]; r3 = a[2]; };
      int a : { return 7; };
    endsequence
    randsequence (main)
      main : n(3) n(4) { r4 = n[1] + n[2]; };
      int n(int k) : { return k * 10; };
    endsequence
    randsequence (main)
      main : f g { r5 = f + g; };
      int f : { return 20; };
      int g : { return 22; };
    endsequence
    chk("18.17.7.production-return-value", r1 == 5);
    chk("18.17.7.repeated-production-array", r2 == 7 && r3 == 7);
    chk("18.17.7.production-argument-return", r4 == 70);
    chk("18.17.7.two-productions", r5 == 42);
    $finish;
  end
endmodule
