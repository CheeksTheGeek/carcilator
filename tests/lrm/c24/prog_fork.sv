// LRM 24.3: when all initial procedures of a program have reached their end the program terminates the
// descendant threads of those procedures (p1's join_none children never run on); the run ends once every
// program is done. $exit (24.7) ends the initial procedures and descendants of its own program only.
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
