// LRM 18.4 / 18.5: constraints over operands wider than 120 bits (variables, state and constants).
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
class W;
  rand bit [199:0] x, y;
  rand bit signed [129:0] s;
  rand bit [255:0] z;
  bit [199:0] lo = 200'h1_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_00;
  bit [199:0] hi = 200'h1_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_FF;
  constraint c_range { x > lo; x < hi; }
  constraint c_sum   { x + y == 200'hFFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF; y > 200'd1000; }
  constraint c_sign  { s < 0; s > -130'sd1000000; }
  constraint c_bits  { z[255:192] == 64'hDEAD_BEEF_0123_4567; ^z == 1'b1; z[3:0] inside {[4'd2:4'd5]}; }
endclass
class P;
  rand bit [127:0] a;
  rand bit [127:0] b;
  constraint c { a * 3 == 128'd300000000000000000000000000000000; b == a + 128'd1; }
endclass
module t;
  W w = new;
  P p = new;
  bit ok_range, ok_sum, ok_sign, ok_bits, ok_vary, ok_off, ok_mul;
  bit [199:0] prev;
  initial begin
    ok_range = 1; ok_sum = 1; ok_sign = 1; ok_bits = 1; ok_vary = 0;
    for (int i = 0; i < 30; i++) begin
      prev = w.x;
      if (!w.randomize()) begin ok_range = 0; break; end
      if (!(w.x > w.lo && w.x < w.hi)) ok_range = 0;
      if (w.x + w.y != 200'hFFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF || w.y <= 1000) ok_sum = 0;
      if (!(w.s < 0 && w.s > -130'sd1000000)) ok_sign = 0;
      if (w.z[255:192] != 64'hDEAD_BEEF_0123_4567 || (^w.z) !== 1'b1 || w.z[3:0] < 2 || w.z[3:0] > 5) ok_bits = 0;
      if (w.x != prev) ok_vary = 1;
    end
    chk("18.5.wide-range-inequalities", ok_range);
    chk("18.5.wide-sum-state-constant", ok_sum);
    chk("18.5.wide-signed", ok_sign);
    chk("18.5.wide-select-reduction-inside", ok_bits);
    chk("18.4.wide-varies", ok_vary);
    w.x.rand_mode(0);
    prev = w.x;
    ok_off = w.randomize() == 0 || w.x == prev;
    chk("18.8.wide-rand-mode-off-keeps-value", w.x == prev);
    ok_mul = p.randomize() && p.a == 128'd100000000000000000000000000000000 && p.b == p.a + 1;
    chk("18.5.wide-multiply-128", ok_mul);
    $finish;
  end
endmodule
