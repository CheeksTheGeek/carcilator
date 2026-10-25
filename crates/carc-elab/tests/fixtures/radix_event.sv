// $displayb/h/o and .triggered.
module t;
  event ev;
  logic [7:0] a = 8'hA5;
  int b = 10;
  string s = "hi";
  initial begin
    $displayb(a, b);
    $displayh(a, b);
    $displayo(a, b);
    $writeb(a);
    $write("\n");
    $writeh("x", a, "\n");
    $display("%0d", ev.triggered);
    -> ev;
    $display("%0d", ev.triggered);
    #1;
    $display("%0d", ev.triggered);
    -> ev;
    wait (ev.triggered);
    #1 wait (ev.triggered == 0) $display("w2");
    $display("done");
    $finish;
  end
endmodule
