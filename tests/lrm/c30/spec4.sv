`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 30.7.1: PATHPULSE$ with a single value (reject = error = 3): a pulse of 3 or more passes
module pp1 (input a, output y);
  assign y = a;
  specify (a => y) = 10; specparam PATHPULSE$ = 3; endspecify
endmodule
// 30.7.1: reject limit 2, error limit 9
module pp2 (input a, output y);
  assign y = a;
  specify specparam PATHPULSE$a$y = (2, 9); (a => y) = 10; endspecify
endmodule
// 30.7.4.1: on-detect
module pp3 (input a, output y);
  assign y = a;
  specify specparam PATHPULSE$a$y = (2, 9); pulsestyle_ondetect y; (a => y) = 10; endspecify
endmodule
// 30.7.4.2: negative pulse, delays (6, 4): the trailing edge is due before the leading one
module sc0 (input a, output y);
  assign y = a;
  specify (a => y) = (6, 4); endspecify
endmodule
module sc1 (input a, output y);
  assign y = a;
  specify showcancelled y; (a => y) = (6, 4); endspecify
endmodule
module sc2 (input a, output y);
  assign y = a;
  specify showcancelled y; pulsestyle_ondetect y; (a => y) = (6, 4); endspecify
endmodule
module t;
  reg a1 = 0, a2 = 0, a3 = 0, a4 = 0, a5 = 0, a6 = 0; wire y1, y2, y3, y4, y5, y6;
  pp1 u1 (a1, y1); pp2 u2 (a2, y2); pp3 u3 (a3, y3); sc0 u4 (a4, y4); sc1 u5 (a5, y5); sc2 u6 (a6, y6);
  initial begin
    #100 a1 = 1; #2 a1 = 0; #20; `CHK("30.7.1.pulse-below-limit-rejected", y1 === 1'b0)
    #20 a1 = 1; #3.5 a1 = 0; #6.6; `CHK("30.7.1.pulse-above-limit-rise", y1 === 1'b1)
    #20; `CHK("30.7.1.pulse-above-limit-falls", y1 === 1'b0)
  end
  initial begin
    #100 a2 = 1; #1 a2 = 0; #30; `CHK("30.7.1.below-reject-limit", y2 === 1'b0)
    #20 a2 = 1; #5 a2 = 0; #4.9; `CHK("30.7.1.between-limits-leading-edge-not-yet", y2 === 1'b0) #0.2; `CHK("30.7.1.between-limits-x", y2 === 1'bx)
    #5; `CHK("30.7.1.between-limits-x-ends", y2 === 1'b0)
    #20 a2 = 1; #12 a2 = 0; #1; `CHK("30.7.1.above-error-limit-passes", y2 === 1'b1) #20; `CHK("30.7.1.above-error-limit-falls", y2 === 1'b0)
  end
  initial begin
    #100 a3 = 1; #5 a3 = 0; #0.1; `CHK("30.7.4.1.on-detect-x-immediately", y3 === 1'bx) #20; `CHK("30.7.4.1.on-detect-ends-at-trailing-edge", y3 === 1'b0)
  end
  initial begin
    #100 a4 = 1; #1 a4 = 0; #20; `CHK("30.7.4.2.default-negative-pulse-cancelled", y4 === 1'b0)
  end
  initial begin
    #100 a5 = 1; #1 a5 = 0; #3.9; `CHK("30.7.4.2.showcancelled-on-event-x-pulse-start", y5 === 1'b0) #0.2; `CHK("30.7.4.2.showcancelled-on-event-x", y5 === 1'bx) #1; `CHK("30.7.4.2.showcancelled-ends", y5 === 1'b0)
  end
  initial begin
    #100 a6 = 1; #1 a6 = 0; #0.1; `CHK("30.7.4.2.showcancelled-on-detect-x-now", y6 === 1'bx)
  end
endmodule
