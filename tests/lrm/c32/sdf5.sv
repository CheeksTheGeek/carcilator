`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module dly (input a, output y);
  assign y = a;
  specify (a => y) = 10; endspecify
endmodule
module t;
  reg a = 0; wire y1, y2, y3;
  dly u1 (a, y1); dly u2 (a, y2); dly u3 (a, y3);
  initial $sdf_annotate("sdf5.sdf", t);
  initial begin
    // pulse width 5: u1 has limits (2, 9) from PATHPULSE: an x pulse; u2 limits 3: passes; u3 limits back to the delay: rejected
    #100 a = 1; #5 a = 0; #5.1;
    `CHK("32.7.pathpulse-x-pulse", y1 === 1'bx)
    `CHK("32.7.iopath-pulse-limits-pass", y2 === 1'b1)
    `CHK("32.7.plain-iopath-resets-limits", y3 === 1'b0)
    #20;
    `CHK("32.7.x-pulse-ends", y1 === 1'b0)
    `CHK("32.7.iopath-pulse-passed-falls", y2 === 1'b0)
  end
endmodule
