// $finish inside a loop must end the thread, and an always block must not re-arm after it.
module t;
  int loops;
  int n;
  initial begin
    #1;
    while (1'b1) begin
      $write("finish in loop\n");
      $finish;
      if (++loops > 100) $stop;
    end
  end
  always begin
    static int counter = 0;
    while (counter < 3) begin
      counter += 1;
      n += 1;
      $display("[%0t] loop %0d", $time, counter);
      #2;
    end
    $display("[%0t] all done", $time);
    $finish;
  end
  final $display("n=%0d loops=%0d", n, loops);
endmodule
