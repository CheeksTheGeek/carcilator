`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module t;
  reg a = 0; wire y;
  buf #(2:3:4) g (y, a);   // min:typ:max, the typical value is selected by default
  wire y2, w2; reg b = 0;
  and #(1:2:3, 4:5:6) g2 (y2, b, 1'b1);   // rise 2, fall 5 (typical)
  assign #(7:8:9) w2 = b;                   // 8
  initial begin
    #50 b = 1; #1.9;
    `CHK("28.16.mintypmax-rise-list-not-yet", y2 === 0)
    #0.2;
    `CHK("28.16.mintypmax-rise-list-2", y2 === 1)
    #10 b = 0; #4.9;
    `CHK("28.16.mintypmax-fall-list-not-yet", y2 === 1)
    #0.2;
    `CHK("28.16.mintypmax-fall-list-5", y2 === 0)
    #20 b = 1; #7.9;
    `CHK("28.16.mintypmax-assign-not-yet", w2 === 0)
    #0.2;
    `CHK("28.16.mintypmax-assign-8", w2 === 1)
    #10 a = 1; #2.9;
    `CHK("28.16.mintypmax-typ-not-yet", y === 0)
    #0.2;
    `CHK("28.16.mintypmax-typ-3", y === 1)
    $finish;
  end
endmodule
