// Original test: string input arguments.
module t;
  import "DPI-C" function int str_len(input string s);
  import "DPI-C" function int str_sum(input string s);
  initial begin
    $display("len %0d", str_len("hello"));
    $display("sum %0d", str_sum("abc"));
    $display("empty %0d", str_len(""));
    $finish;
  end
endmodule
