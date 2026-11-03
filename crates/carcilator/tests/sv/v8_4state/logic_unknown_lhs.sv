// `l && r` / `l || r`: an X or Z left operand does not decide the result, so the right operand
// (here a call with output) is evaluated (LRM 11.4.7); a known deciding left operand skips it.
module t;
  function logic f(logic a);
    if (a === 1'b1) $write("1");
    else if (a === 1'b0) $write("0");
    else if (a === 1'bx) $write("x");
    else if (a === 1'bz) $write("z");
    else $stop;
    $write("\n");
    return a;
  endfunction
  logic r;
  initial begin
    r = (f('x) && f(0)); $display("r=%b", r);
    r = (f('x) && f(1)); $display("r=%b", r);
    r = (f(1) && f('z)); $display("r=%b", r);
    r = (f(0) && f(1)); $display("r=%b", r);
    r = (f('x) || f(1)); $display("r=%b", r);
    r = (f('z) || f(0)); $display("r=%b", r);
    r = (f(1) || f(0)); $display("r=%b", r);
    $finish;
  end
endmodule
