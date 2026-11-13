module t;
  initial begin
    $display("before");
    #3 $fatal(1, "level one");
    $display("after");
  end
endmodule
