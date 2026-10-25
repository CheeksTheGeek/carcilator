// A fork branch disables a named block of a sibling branch; the join is released.
module t;
  int x;
  initial begin
    fork
      begin : check1
        #10;
        x = 99;
      end
      begin
        #3;
        disable check1;
      end
    join
    $display("[%0t] x=%0d", $time, x);
    $finish;
  end
endmodule
