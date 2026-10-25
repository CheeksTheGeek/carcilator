// A fork branch disables the block that contains the fork: the join is abandoned.
module t;
  int x;
  initial begin
    begin : outer
      fork
        begin #2; disable outer; end
        begin #5; x = 5; end
      join
      x = 7;
    end
    $display("[%0t] x=%0d", $time, x);
    $finish;
  end
endmodule
