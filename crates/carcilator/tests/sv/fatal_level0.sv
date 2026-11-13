module t;
  initial begin
    $display("before");
    #3 $fatal(0, "level zero");
    $display("after");
  end
endmodule
