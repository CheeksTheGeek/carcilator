// LRM 11.4.7 / 11.4.11: the operand that is not selected is not evaluated, so its side effects do not happen.
module t;
  int n, k, c;
  function automatic int bump(); c++; return 1; endfunction
  initial begin
    n = 0; c = 0; k = 0;
    if (0 && (k++ > 0)) n = 1;
    if (1 || (k++ > 0)) n = 2;
    if (k == 0) $display("PASS 11.4.7-incr-skipped"); else $display("FAIL 11.4.7-incr-skipped k=%0d", k);
    if (0 && bump() == 1) n = 3;
    if (1 || bump() == 1) n = 4;
    n = (1 ? 5 : bump());
    n = (0 ? bump() : 6);
    if (c == 0 && n == 6) $display("PASS 11.4.7-call-skipped"); else $display("FAIL 11.4.7-call-skipped c=%0d", c);
    if (1 && (k++ >= 0)) n = 7;
    if (k == 1) $display("PASS 11.4.7-incr-taken"); else $display("FAIL 11.4.7-incr-taken k=%0d", k);
    if (0 ? (k++ > 0) : 1) n = 8;
    if (k == 1) $display("PASS 11.4.11-arm-skipped"); else $display("FAIL 11.4.11-arm-skipped k=%0d", k);
    $finish;
  end
endmodule
