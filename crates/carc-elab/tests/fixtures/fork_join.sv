// fork/join, join_any and join_none with delays inside the branches.
module t;
  int a, b;
  initial begin
    fork
      begin #5 a = 1; $display("t=%0t a", $time); end
      begin #3 b = 2; $display("t=%0t b", $time); end
    join
    $display("t=%0t join a=%0d b=%0d", $time, a, b);
    fork
      begin #10 $display("t=%0t slow", $time); end
      begin #2 $display("t=%0t fast", $time); end
    join_any
    $display("t=%0t after join_any", $time);
    fork
      #4 $display("t=%0t none1", $time);
      #6 $display("t=%0t none2", $time);
    join_none
    $display("t=%0t after join_none", $time);
    #20;
    $display("t=%0t end", $time);
    $finish;
  end
endmodule

// Empty forks are no-ops; a one-statement fork runs it.
module t2;
  initial begin
    #1;
    fork : f1
    join : f1
    fork
    join_any
    fork
    join_none
    fork : one
      $display("one-statement fork");
    join : one
  end
endmodule
