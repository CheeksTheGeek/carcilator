`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 30.4.2: a module path destination may be a bit-select or part-select of a vector port
// (specify_output_terminal_descriptor); the bits no path names follow the module logic at once
module m (input a, input b, input c, output [3:0] y);
  assign y = {b, b, c, a};
  specify (a => y[0]) = 5; (b *> y[3:2]) = 8; endspecify
endmodule
module m2 (input a, output [7:0] z);
  assign z = {8{a}};
  specify (a *> z[7:4]) = 3; (a *> z[1 +: 2]) = 6; endspecify
endmodule
module t;
  reg a = 0, b = 0, c = 0, a2 = 0;
  wire [3:0] y; wire [7:0] z;
  m u (a, b, c, y);
  m2 u2 (a2, z);
  initial begin
    #50 `CHK("30.4.2.select-initial", y === 4'b0000 && z === 8'h00)
    #50 a = 1; b = 1; c = 1;
    #0.5 `CHK("30.4.2.unnamed-bit-immediate", y[1] === 1'b1)
    `CHK("30.4.2.bit-select-not-yet", y[0] === 1'b0)
    `CHK("30.4.2.part-select-not-yet", y[3:2] === 2'b00)
    #4 `CHK("30.4.2.bit-select-before-delay", y[0] === 1'b0)
    #1 `CHK("30.4.2.bit-select-after-delay", y[0] === 1'b1)
    `CHK("30.4.2.part-select-still-old", y[3:2] === 2'b00)
    #2 `CHK("30.4.2.part-select-before-delay", y[3:2] === 2'b00)
    #1 `CHK("30.4.2.part-select-after-delay", y[3:2] === 2'b11)
    #100 b = 0;
    #7 `CHK("30.4.2.part-select-fall-pending", y[3:2] === 2'b11)
    #2 `CHK("30.4.2.part-select-fall", y[3:2] === 2'b00)
  end
  initial begin
    #300 a2 = 1;
    #1 `CHK("30.4.2.indexed-uncovered-bits-immediate", z === 8'b0000_1001)
    #3 `CHK("30.4.2.upper-part-after-3", z === 8'b1111_1001)
    #3 `CHK("30.4.2.indexed-part-after-6", z === 8'hff)
  end
  initial #500 $finish;
endmodule
