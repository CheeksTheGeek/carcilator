module t;
  initial begin
    $display("before");
    #3 $finish;
  end
endmodule
