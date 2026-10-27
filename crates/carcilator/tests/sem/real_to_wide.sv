// real -> integer conversion is the exact integer modulo 2^width, never saturated
// (VL_RTOIROUND_*; t_real_cast, t_math_real_round).
module t;
  typedef logic [85:0] big_t;
  real r;
  big_t b;
  int i;
  initial begin
    r = 5.123e4 * 1.234e4 * 1.234e4 * 1.234e4 * 1.234e4 * 1.234e4;
    b = big_t'(r);
    i = int'(3.5e9);
    if (b == 86'd14658858556946445812891648 && i == -794967296) $write("PASS\n");
    else $write("FAIL %0d %0d\n", b, i);
    $finish;
  end
endmodule
