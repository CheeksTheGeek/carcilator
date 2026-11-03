module t;
  logic foo = 0;
  logic clk = 0;
  logic [1:0] bar = 2'b00;
  int ch = 0, ps = 0, ng = 0, cb = 0;
  always @(foo) ch++;
  always @(posedge clk) ps++;
  always @(negedge clk) ng++;
  always @(bar) cb++;
  initial begin
    #1;
    $display("t=1: ch=%0d ps=%0d ng=%0d cb=%0d", ch, ps, ng, cb);
    clk = 1; foo = 1; bar = 2'b01;
    #1;
    $display("t=2: ch=%0d ps=%0d ng=%0d cb=%0d", ch, ps, ng, cb);
    $finish;
  end
endmodule
