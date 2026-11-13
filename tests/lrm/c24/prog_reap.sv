// LRM 24.3: a forever monitor forked from a program initial is terminated when the initial reaches its end;
// the run then ends (implicit $finish) without a time limit.
module t;
  bit clk = 0; always #5 clk = ~clk;
  program p;
    initial begin
      fork forever begin @(posedge clk); $display("mon t=%0t", $time); end join_none
      #22;
      $display("main done t=%0t", $time);
    end
  endprogram
  p pp();
  final $display("final t=%0t", $time);
endmodule
