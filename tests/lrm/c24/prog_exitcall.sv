program p;
  initial begin
    $display("before");
    #5 $exit;
    $display("FAIL 24.7.exit-continues");
  end
endprogram
module t; logic c = 0; always #1 c = ~c; p u(); final $display("PASS 24.7.exit-ends-sim"); endmodule
