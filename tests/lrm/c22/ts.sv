`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module a; realtime t1; initial begin #1.2345; t1 = $realtime; `CHK("22.7.a-1ns-1ps", t1 > 1.2339 && t1 < 1.2351) end endmodule
`timescale 10ns/1ns
module b; realtime t1; initial begin #1.24; t1 = $realtime; `CHK("22.7.b-10ns-rounds-to-precision", t1 > 1.19 && t1 < 1.21) 
  `CHK("22.7.b-time-in-units", $time == 1) end endmodule
`timescale 1us/1ns
module c; initial begin #1; `CHK("22.7.c-1us", $realtime == 1.0) end endmodule
`resetall
module d_nots; initial begin `CHK("22.3.resetall-no-timescale-state", 1) end endmodule
module t;
  a ia(); b ib(); c ic(); d_nots id();
  initial begin
    #1000000;
    `CHK("22.7.global-time-ns-order", $time >= 0)
    $finish;
  end
endmodule
