module t;
  initial begin
    $display("before");
    #3 $finish(2);
    $display("after");
  end
endmodule
