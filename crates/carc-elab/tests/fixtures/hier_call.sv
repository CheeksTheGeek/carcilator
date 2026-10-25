module cal;
  function automatic int dbl(int x); return 2*x + id; endfunction
  int id = 1;
  task automatic bump(); id++; endtask
endmodule
module t;
  cal c1();
  cal c2();
  initial begin
    c2.id = 10;
    c2.bump();
    $display("%0d %0d %0d", c1.dbl(5), c2.dbl(5), c2.id);
    $finish;
  end
endmodule
