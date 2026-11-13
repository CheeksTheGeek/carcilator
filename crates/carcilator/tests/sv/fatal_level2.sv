module t;
  initial begin
    $display("before");
    #3 $fatal(2, "level two");
    $display("after");
  end
endmodule
