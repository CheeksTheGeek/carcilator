`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
`define TCMOD(name, chk) module name(input a, input b, output reg n); initial n = 0; specify chk endspecify endmodule
`TCMOD(m_ts,   $timeskew(posedge a, posedge b, 5, n);)
`TCMOD(m_tse,  $timeskew(posedge a, posedge b, 5, n, 1);)
`TCMOD(m_tser, $timeskew(posedge a, posedge b, 5, n, 1, 1);)
`TCMOD(m_fs,   $fullskew(posedge a, posedge b, 5, 7, n);)
module t;
  // --- $timeskew, timer-based (31.4.2): the violation comes when the limit elapses
  reg a1 = 0, b1 = 0; wire n1; m_ts u1 (a1, b1, n1);
  initial begin
    #100 a1 = 1; #4.9; `CHK("31.4.2.timer-not-yet", n1 === 1'b0) #0.2; `CHK("31.4.2.timer-violation-at-limit", n1 === 1'b1)
    #10 b1 = 1; #0.001; `CHK("31.4.2.dormant-after-violation", n1 === 1'b1)
    #20 a1 = 0; b1 = 0; #10 a1 = 1; #3 b1 = 1; #10 `CHK("31.4.2.data-within-limit-no-violation", n1 === 1'b1)
    #20 a1 = 0; b1 = 0; #10 a1 = 1; b1 = 1; #10 `CHK("31.4.2.simultaneous-no-violation", n1 === 1'b1)
  end
  // --- $timeskew, event-based (31.4.2)
  reg a2 = 0, b2 = 0; wire n2; m_tse u2 (a2, b2, n2);
  initial begin
    #100 a2 = 1; #6 b2 = 1; #0.001; `CHK("31.4.2.event-based-late", n2 === 1'b1)
    #5 b2 = 0; #1 b2 = 1; #0.001; `CHK("31.4.2.event-based-dormant-after-first", n2 === 1'b1)
    #20 b2 = 0; a2 = 0; #10 a2 = 1; #3 b2 = 1; #0.001; `CHK("31.4.2.event-based-within-limit", n2 === 1'b1)
  end
  reg a3 = 0, b3 = 0; wire n3; m_tser u3 (a3, b3, n3);
  initial begin
    #100 a3 = 1; #6 b3 = 1; #0.001; `CHK("31.4.2.remain-active-first", n3 === 1'b1)
    #5 b3 = 0; #1 b3 = 1; #0.001; `CHK("31.4.2.remain-active-second-violates-too", n3 === 1'b0)
  end
  // --- $fullskew (31.4.3): limits 5 (data after reference) and 7 (reference after data)
  reg a4 = 0, b4 = 0; wire n4; m_fs u4 (a4, b4, n4);
  initial begin
    #100 a4 = 1; #4.9; `CHK("31.4.3.not-yet", n4 === 1'b0) #0.2; `CHK("31.4.3.reference-first-limit-5", n4 === 1'b1)
    #50 a4 = 0; b4 = 0; #10 b4 = 1; #6.9; `CHK("31.4.3.data-first-not-yet", n4 === 1'b1) #0.2; `CHK("31.4.3.data-first-limit-7", n4 === 1'b0)
    #50 a4 = 0; b4 = 0; #10 b4 = 1; #6 a4 = 1; #20 `CHK("31.4.3.reference-within-7-no-violation", n4 === 1'b0)
    #50 a4 = 0; b4 = 0; #10 a4 = 1; #3 b4 = 1; #20 `CHK("31.4.3.data-within-5-no-violation", n4 === 1'b0)
  end
  initial #1000 $finish;
endmodule
