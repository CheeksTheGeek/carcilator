// Sequential constants: a module variable written only by a method of a class declared in the
// module is not constant (the write is in the class's body, not in the module's).
module top;
  int fails = 0;
  logic clk = 0;
  class C;
    function void bump();
      fails++;
    endfunction
  endclass
  C c;
  always #5 clk = ~clk;
  always @(posedge clk) $display("fails=%0d", fails);
  initial begin
    c = new;
    #7 c.bump();
    #10 c.bump();
    #10 $finish;
  end
endmodule
