// Procedural assign/deassign of a concatenation (t_assign_deassign_concat).
module t;
  reg a, b, c, d, control;
  reg clock = 0;
  always @(posedge clock) {a, b, c, d} = 4'h3;
  always @(control)
    if (control) assign {a, b, c, d} = 4'h2;
    else deassign {a, b, c, d};
  always begin
    #2;
    clock = ~clock;
  end
  initial begin
    #3;
    if ({a, b, c, d} !== 4'h3) $display("FAIL 1 %h", {a, b, c, d});
    #2 control = 1;
    #1;
    if ({a, b, c, d} !== 4'h2) $display("FAIL 2 %h", {a, b, c, d});
    #3 control = 0;
    #2;
    if ({a, b, c, d} !== 4'h3) $display("FAIL 3 %h", {a, b, c, d});
    $display("PASS");
    $finish;
  end
endmodule
