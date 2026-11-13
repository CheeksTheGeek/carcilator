`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module bufc (input a, output y);
  assign y = a;
  specify (a => y) = 1; endspecify
endmodule
module t;
  reg a = 0; wire y1, y2, y3;
  bufc u1 (a, y1);
  bufc u2 (y1, y2);
  bufc u3 (a, y3);
  initial $sdf_annotate("sdf4.sdf", t);
  initial begin
    #100 a = 1;
    #0.9; `CHK("32.4.4.u1-path-delay-not-yet", y1 === 1'b0) #0.2; `CHK("32.4.4.u1-path-delay", y1 === 1'b1)
    #3.8; `CHK("32.4.4.interconnect-rise-3-not-yet", y2 === 1'b0)   // 1 + 3 + 1 = 5 after a
    #0.2; `CHK("32.4.4.interconnect-rise-3", y2 === 1'b1)
    `CHK("32.4.4.port-delay-5-not-yet", y3 === 1'b0)                // 5 + 1 = 6 after a
    #1.0; `CHK("32.4.4.port-delay-5", y3 === 1'b1)
    #50 a = 0;
    #5.8; `CHK("32.4.4.interconnect-fall-4-not-yet", y2 === 1'b1)   // 1 + 4 + 1 = 6
    #0.4; `CHK("32.4.4.interconnect-fall-4", y2 === 1'b0)
  end
endmodule
