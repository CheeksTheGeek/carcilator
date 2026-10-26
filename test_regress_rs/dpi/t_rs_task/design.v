// Original test: import task with output and inout arguments.
module t;
  import "DPI-C" task divmod(input int a, input int b, output int q, output int r, inout int calls);
  int q, r, calls;
  initial begin
    calls = 0;
    divmod(17, 5, q, r, calls);
    $display("q=%0d r=%0d calls=%0d", q, r, calls);
    divmod(100, 7, q, r, calls);
    $display("q=%0d r=%0d calls=%0d", q, r, calls);
    $finish;
  end
endmodule
