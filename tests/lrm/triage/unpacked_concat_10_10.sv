// LRM 10.10: an unpacked array concatenation builds a fixed-size array from elements and spliced arrays.
module t;
  int a[2] = '{1, 2};
  int b[4];
  int c[3:0];
  int d[2];
  function automatic int sum(int x[3]); return x[0] + x[1] * 10 + x[2] * 100; endfunction
  initial begin
    b = {a, 5, 6};
    if (b[0] == 1 && b[1] == 2 && b[2] == 5 && b[3] == 6) $display("PASS 10.10-fixed-concat"); else $display("FAIL 10.10-fixed-concat");
    c = {7, a, 9};
    if (c[3] == 7 && c[2] == 1 && c[1] == 2 && c[0] == 9) $display("PASS 10.10-descending-target"); else $display("FAIL 10.10-descending-target");
    d = {a};
    if (d[0] == 1 && d[1] == 2) $display("PASS 10.10-single-array"); else $display("FAIL 10.10-single-array");
    if (sum({a, 3}) == 321) $display("PASS 10.10-concat-actual"); else $display("FAIL 10.10-concat-actual");
    $finish;
  end
endmodule
