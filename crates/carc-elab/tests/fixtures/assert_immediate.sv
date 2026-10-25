// Immediate assertions and the severity tasks, in V3Assert's message format
// ([time] %Severity: file:line: Assertion failed in %m: text); an error stops the run.
module sub;
  initial begin
    #2;
    $warning("from %m");
    $info;
  end
endmodule
module t;
  int x = 1;
  sub s();
  initial begin
    assert (x == 1) $display("pass1"); else $display("fail1");
    assert (x == 2) $display("pass2"); else $display("fail2");
    assume (x == 3) else $display("assume failed");
    assert (x == 1);
    cover (x == 1) $display("covered");
    assert final (x == 1);
    assert #0 (x == 4) else $display("deferred fail");
    #5 $warning("w %0d", x);
    $info("i");
    assert (x == 2);
    $display("not reached");
  end
endmodule
