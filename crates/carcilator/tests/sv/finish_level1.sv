module t;
  initial begin
    $display("before");
    #3 $finish(1);
    $display("after");
  end
endmodule
