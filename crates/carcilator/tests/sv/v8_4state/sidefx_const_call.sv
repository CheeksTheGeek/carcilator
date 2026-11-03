// A call with constant arguments whose body has a side effect must run (and print) each time.
module t;
  function automatic int g1(int a);
    $display("g1 %0d", a);
    return a;
  endfunction
  function automatic int g2(int a);
    return g1(a + 1);
  endfunction
  int q, v;
  initial begin
    v = 5;
    q = g1(v);
    q = g1(7);
    q = g2(9) + 1;
    $display("q=%0d", q);
    $finish;
  end
endmodule
