`timescale 1ns/1ps
`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 30.4: a module path may end at an inout port; the delay applies to what the module drives, a
// value driven onto the port from outside is not delayed
module pad (inout io, input d, input en);
  assign io = en ? d : 1'bz;
  specify
    (d => io) = 5;
  endspecify
endmodule
module t;
  wire io;
  reg d = 0, en = 1, ext = 1'bz;
  assign io = ext;
  pad p (io, d, en);
  initial begin
    #10;
    d = 1;
    #4;
    `CHK("30.4.inout-dest-before-delay", io === 1'b0)
    #2;
    `CHK("30.4.inout-dest-after-delay", io === 1'b1)
    en = 0; #10;
    `CHK("30.4.inout-released", io === 1'bz)
    ext = 0; #1;
    `CHK("30.4.external-driver-undelayed", io === 1'b0)
    ext = 1'bz; en = 1; d = 0; #4;
    `CHK("30.4.inout-dest-fall-before-delay", io === 1'bz)
    #2;
    `CHK("30.4.inout-dest-fall-after-delay", io === 1'b0)
  end
endmodule
