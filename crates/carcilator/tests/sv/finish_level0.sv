module t;
  initial begin
    $display("before");
    #3 $finish(0);
  end
endmodule
