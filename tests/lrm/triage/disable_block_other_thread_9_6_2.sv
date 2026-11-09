// LRM 9.6.2: disable <block_identifier> terminates the named block, also when another process executes the disable.
module t;
  int n;
  initial begin
    fork
      begin : blk
        #10 n = 1;
      end
    join_none
    #1 disable blk;
    #20;
    if (n == 0) $display("PASS 9.6.2-disable-other-thread"); else $display("FAIL 9.6.2-disable-other-thread n=%0d", n);
    $finish;
  end
endmodule
