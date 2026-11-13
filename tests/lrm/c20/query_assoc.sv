`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 20.7 on associative arrays with an integral index; 20.6.2 $bits of a string variable.
module t;
  int aa[int]; int ea[int]; logic [3:0] ua[logic [3:0]]; string s = "hello"; integer r;
  initial begin
    aa[3] = 1; aa[7] = 2; aa[-4] = 3; ua[4'd9] = 0;
    `CHK("20.7.assoc-size", $size(aa) == 3 && $size(ea) == 0)
    `CHK("20.7.assoc-left", $left(aa) == 0)
    `CHK("20.7.assoc-right-highest-index", $right(aa) == 32'h7fff_ffff && $right(ua) == 15)
    `CHK("20.7.assoc-increment", $increment(aa) == -1)
    `CHK("20.7.assoc-low-high", $low(aa) == -4 && $high(aa) == 7 && $low(ua) == 9 && $high(ua) == 9)
    r = $low(ea); `CHK("20.7.assoc-low-empty-x", r === 32'bx)
    r = $high(ea); `CHK("20.7.assoc-high-empty-x", r === 32'bx)
    `CHK("20.6.bits-string-var", $bits(s) == 40)
    s = ""; `CHK("20.6.bits-string-var-empty", $bits(s) == 0)
    $finish;
  end
endmodule
