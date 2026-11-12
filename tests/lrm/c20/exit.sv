// 20.2: $exit in a program ends the simulation (after the program's reactive work); the module
// that would continue later never does.
program p;
  initial begin
    #3 $display("PASS 20.2.exit-prog-reached");
    $exit;
    $display("FAIL 20.2.exit-prog-continues");
  end
endprogram
module t;
  p pi();
  initial begin
    #10 $display("FAIL 20.2.exit-module-continues");
    #10 $finish;
  end
endmodule
