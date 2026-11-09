`timescale 1ns/1ps
`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  time tt; realtime rt; reg [31:0] st;
  initial begin
    #1.5;
    tt = $time; rt = $realtime; st = $stime;
    `CHK("20.3.time-rounds", tt == 2)
    `CHK("20.3.realtime-frac", rt == 1.5)
    `CHK("20.3.stime-32bit", st == 2)
    #1.4;
    `CHK("20.3.time-rounds-down", $time == 3)
    `CHK("20.3.realtime-ps", $realtime > 2.89 && $realtime < 2.91)
    `CHK("20.3.time-is-64bit", $bits($time) == 64)
    `CHK("20.3.stime-is-32bit", $bits($stime) == 32)
    `CHK("20.3.realtime-is-real", $bits($realtime) == 64)
    $timeformat(-9, 3, " ns", 12);
    $display("TF[%t]", $realtime);
    $timeformat(-12, 0, "ps", 8);
    $display("TF2[%t]", $realtime);
    $printtimescale;
    $printtimescale(t);
    $finish;
    $display("NOTE 20.2.finish-process-continues");
  end
endmodule
