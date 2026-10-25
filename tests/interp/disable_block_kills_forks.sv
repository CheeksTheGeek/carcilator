// disable of a named block ends the rest of the block and the processes it forked (LRM 9.6.2).
module t;
  int s;
  initial begin : blk
    fork
      begin #5; s = 1; end
      begin #2; s = 2; end
    join_none
    #1;
    $display("[%0t] disabling blk", $time);
    disable blk;
    $display("not reached");
  end
  initial begin
    #10;
    $display("[%0t] s=%0d", $time, s);
    $finish;
  end
endmodule
