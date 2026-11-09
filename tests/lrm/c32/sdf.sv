`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module buf1 (input a, output y);
  assign y = a;
  specify (a => y) = 1; endspecify
endmodule
module t;
  reg a = 0; wire y;
  buf1 u (a, y);
  initial begin
    $sdf_annotate("sdf.sdf", u);
    #10 a = 1; #5.9;
    `CHK("32.3.sdf-iopath-annotated-not-yet", y === 0)
    #0.2;
    `CHK("32.3.sdf-iopath-annotated-6ns", y === 1)
    $finish;
  end
endmodule
