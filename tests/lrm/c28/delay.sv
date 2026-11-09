`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module t;
  reg a = 0;
  wire y1, y2, y3;
  buf #3 g1 (y1, a);                 // one delay: all transitions
  buf #(2, 5) g2 (y2, a);            // rise 2, fall 5
  bufif1 #(1, 2, 4) g3 (y3, a, en);  // rise, fall, turn-off
  reg en = 1;
  wire nw; assign #4 nw = a;         // continuous assign delay
  wire #6 dw = a;                    // net delay
  initial begin
    a = 0; #20;
    a = 1; #1.9;
    `CHK("28.16.single-delay-not-yet", y1 === 0)
    #1.2;
    `CHK("28.16.single-delay-3", y1 === 1)
    `CHK("28.16.rise-delay-2", y2 === 1)
    #30 a = 0; #4.9;
    `CHK("28.16.fall-delay-5-not-yet", y2 === 1)
    #0.2;
    `CHK("28.16.fall-delay-5", y2 === 0)
    #10;
    a = 1; #3.9;
    `CHK("28.16.assign-delay-4-not-yet", nw === 0)
    #0.2;
    `CHK("28.16.assign-delay-4", nw === 1)
    #2;
    `CHK("28.16.net-delay-6", dw === 1)
    #20; en = 0; #3.9;
    `CHK("28.16.turnoff-delay-4-not-yet", y3 === 1)
    #0.2;
    `CHK("28.16.turnoff-delay-4-z", y3 === 1'bz)
    // inertial pulse rejection: a pulse shorter than the delay is swallowed
    #20; a = 0; #10; a = 1; #1; a = 0; #10;
    `CHK("28.16.inertial-pulse-filtered", y1 === 0)
    $finish;
  end
endmodule
