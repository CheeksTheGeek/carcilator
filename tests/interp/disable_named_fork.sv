// A named fork that has already completed (join_none) is disabled later: its children end,
// the disabler continues.
module t;
  int a, b;
  initial begin
    fork : fk
      begin #3; a = 1; end
      begin #4; b = 1; end
    join_none
    #1;
    disable fk;
    #10;
    $display("[%0t] a=%0d b=%0d", $time, a, b);
    $finish;
  end
endmodule
