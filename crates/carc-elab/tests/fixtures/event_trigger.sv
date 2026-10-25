module t;
  event e, f;
  int n = 0;
  always @(e) begin n++; $display("e at %0t n=%0d", $time, n); end
  always @(f) $display("f at %0t", $time);
  initial begin
    #1 -> e;
    #1 ->> f;
    #1 -> e;
    #1 $display("n=%0d", n);
    $finish;
  end
endmodule
