// $test$plusargs and $value$plusargs return int, not a 1-bit flag (t_runflag_seed).
module t;
  integer x;
  int a, b;
  initial begin
    a = $test$plusargs("nope");
    b = $value$plusargs("NOPE=%d", x);
    if ($bits($test$plusargs("n")) == 32 && $bits($value$plusargs("N=%d", x)) == 32
        && a == 0 && b == 0 && ($value$plusargs("N=%d", x) !== 32'd1)) $write("PASS\n");
    else $write("FAIL %0d %0d\n", a, b);
    $finish;
  end
endmodule
