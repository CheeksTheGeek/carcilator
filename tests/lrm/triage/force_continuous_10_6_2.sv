// LRM 10.6.2: a procedural force overrides continuously: the forced expression is re-evaluated when its operands change.
module t;
  reg a; reg b;
  initial begin
    a = 0; b = 0;
    force b = a;
    a = 1; #1;
    if (b === 1'b1) $display("PASS 10.6.2-force-follows-rhs"); else $display("FAIL 10.6.2-force-follows-rhs b=%b", b);
    a = 0; #1;
    if (b === 1'b0) $display("PASS 10.6.2-force-follows-rhs-again"); else $display("FAIL 10.6.2-force-follows-rhs-again b=%b", b);
    $finish;
  end
endmodule
