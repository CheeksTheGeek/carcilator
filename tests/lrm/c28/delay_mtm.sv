`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module t;
  reg a = 0; wire y;
  buf #(2:3:4) g (y, a);   // min:typ:max, the typical value is selected by default
  initial begin
    #10 a = 1; #2.9;
    `CHK("28.16.mintypmax-typ-not-yet", y === 0)
    #0.2;
    `CHK("28.16.mintypmax-typ-3", y === 1)
    $finish;
  end
endmodule
