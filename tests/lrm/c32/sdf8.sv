`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 32.4.3: SDF LABEL annotates specparams; expressions containing them are evaluated again
module clock (output reg c);
  specparam dhigh = 100, dlow = 100;
  initial begin
    c = 0; #1;
    forever begin #dhigh c = 1; #dlow c = 0; end
  end
endmodule
module pth (input a, output z);
  specparam cap = 2;
  assign z = a;
  specify (a => z) = 1.4 * cap + 0.7; endspecify
endmodule
module chk (input clk, input d, output reg n);
  specparam tsu = 1;
  initial n = 0;
  specify $setup(d, posedge clk, tsu, n); endspecify
endmodule
module t;
  wire c, z2, z3, n;
  reg a = 0, clk = 0, d = 0;
  clock u1 (c);
  pth u2 (a, z2);
  pth u3 (a, z3);
  chk u4 (clk, d, n);
  initial $sdf_annotate("sdf8.sdf", t);
  initial begin
    #60.5 `CHK("32.4.3.procedural-delay-before-rise", c === 1'b0)
    #1 `CHK("32.4.3.procedural-dhigh-60", c === 1'b1)
    #39 `CHK("32.4.3.high-until-dlow", c === 1'b1)
    #1 `CHK("32.4.3.procedural-dlow-40", c === 1'b0)
    #59 `CHK("32.4.3.second-period-low", c === 1'b0)
    #1 `CHK("32.4.3.second-period-rise", c === 1'b1)
  end
  initial begin
    #200 a = 1;
    #7.69 `CHK("32.4.3.path-expression-reevaluated-before", z2 === 1'b0)
    #0.02 `CHK("32.4.3.path-expression-reevaluated-after", z2 === 1'b1)
    `CHK("32.4.3.increment-keeps-old-value-before", z3 === 1'b0)
    #2.8 `CHK("32.4.3.increment-path-delay-10.5", z3 === 1'b1)
  end
  initial begin
    // setup limit annotated to 6: data 5 before the clock edge violates
    #300 d = 1; #5 clk = 1; #0.01
    `CHK("32.4.3.timing-check-limit-annotated", n === 1'b1)
  end
  initial #400 $finish;
endmodule
