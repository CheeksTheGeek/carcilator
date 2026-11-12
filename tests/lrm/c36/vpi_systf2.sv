module t;
  logic [3:0] a = 4'b10x1;
  int x = 5;
  logic [69:0] w = 70'h3f0f0f0f0f0f0f0f0f;
  int r;
  initial begin
    r = $pli_inc(x);
    if (x == 6 && r == 5) $display("PASS 38.37.put-value-on-variable-argument"); else $display("FAIL 38.37.put-value-on-variable-argument x=%0d r=%0d", x, r);
    r = $pli_isx(a);
    if (r == 1) $display("PASS 38.15.four-state-argument-vector"); else $display("FAIL 38.15.four-state-argument-vector r=%0d", r);
    r = $pli_isx(4'b1010);
    if (r == 0) $display("PASS 38.37.constant-argument"); else $display("FAIL 38.37.constant-argument r=%0d", r);
    $pli_hex(w);
    r = $pli_noargs();
    if (r == 7) $display("PASS 38.37.no-argument-function"); else $display("FAIL 38.37.no-argument-function r=%0d", r);
    r = $pli_inc(x) + $pli_inc(x);
    if (r == 6 + 7 && x == 8) $display("PASS 38.37.function-in-expression"); else $display("FAIL 38.37.function-in-expression r=%0d x=%0d", r, x);
    $pli_str("hey", 1.5);
    $finish;
  end
endmodule
