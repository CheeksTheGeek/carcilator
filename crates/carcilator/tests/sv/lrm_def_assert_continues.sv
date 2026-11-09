module t;
  reg clk = 0; always #1 clk = ~clk;
  initial begin
    assert (0);
    assert #0 (0);
    #1 $display("after");
    #9 $display("end");
    $error("explicit");
    $finish;
  end
  assert property (@(posedge clk) 0);
endmodule
