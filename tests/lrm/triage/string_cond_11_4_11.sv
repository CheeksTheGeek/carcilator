// LRM 11.4.11 + 6.16: a string used as a conditional predicate is converted to an integral value; the empty string is 0
// (false) and any non-empty string is nonzero (true). The point of the probe: the compiler must not panic on it.
module t;
  string s;
  int n;
  initial begin
    s = "";   n = s ? 2 : 0;
    if (n == 0) $display("PASS 11.4.11-string-cond-empty"); else $display("FAIL 11.4.11-string-cond-empty n=%0d", n);
    s = "ab"; n = s ? 2 : 0;
    if (n == 2) $display("PASS 11.4.11-string-cond-nonempty"); else $display("FAIL 11.4.11-string-cond-nonempty n=%0d", n);
    $finish;
  end
endmodule
