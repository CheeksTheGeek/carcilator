module t;
  int n;
  initial begin
    fork
      begin #5; n = n + 1; end
      begin #6; n = n + 10; end
    join_none
    #2;
    disable fork;
    #10;
    $display("[%0t] n=%0d", $time, n);
    fork
      begin #1; n = n + 100; end
    join
    $display("[%0t] n=%0d", $time, n);
    $finish;
  end
endmodule
