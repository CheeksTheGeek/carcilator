// LRM 24.3/24.7: the run ends after the descendants of every program initial have ended;
// $exit ends only the initial procedures of its own program.
program p1;
  initial begin
    fork
      begin #10 $display("p1 child A t=%0t", $time); end
      begin #20 $display("p1 child B t=%0t", $time); end
    join_none
    $display("p1 initial done t=%0t", $time);
  end
endprogram
program p2;
  initial begin #50 $display("FAIL p2 not exited"); end
  initial begin
    fork begin #5 $display("p2 exit t=%0t", $time); $exit; end join_none
    #100 $display("FAIL p2 second initial survived");
  end
endprogram
module t;
  p1 a();
  p2 b();
  initial #200 $display("FAIL design initial outlived the programs");
  always #1 ;
  final $display("final t=%0t", $time);
endmodule
