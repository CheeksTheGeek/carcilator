`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// IEEE 1800-2023 31.6 example 2: a D flip-flop with module path delays, timing checks and a
// notifier that sets the edge-sensitive UDP's output to x on a violation
primitive posdff_udp(q, clock, data, preset, clear, notifier);
  output q; reg q;
  input clock, data, preset, clear, notifier;
  table
    //clock data p c notifier state q
    r 0 1 1 ? : ? : 0 ;
    r 1 1 1 ? : ? : 1 ;
    p 1 ? 1 ? : 1 : 1 ;
    p 0 1 ? ? : 0 : 0 ;
    n ? ? ? ? : ? : - ;
    ? * ? ? ? : ? : - ;
    ? ? 0 1 ? : ? : 1 ;
    ? ? * 1 ? : 1 : 1 ;
    ? ? 1 0 ? : ? : 0 ;
    ? ? 1 * ? : 0 : 0 ;
    ? ? ? ? * : ? : x ;
  endtable
endprimitive
module dff(q, qbar, clock, data, preset, clear);
  output q, qbar;
  input clock, data, preset, clear;
  reg notifier; wire enable, ffout;
  and (enable, preset, clear);
  not (qbar, ffout);
  buf (q, ffout);
  posdff_udp (ffout, clock, data, preset, clear, notifier);
  specify
    specparam tSU = 10, tHD = 1, tPW = 25, tWPC = 10, tREC = 5;
    specparam tPLHc = 4:6:9, tPHLc = 5:8:11;
    specparam tPLHpc = 3:5:6, tPHLpc = 4:7:9;
    (clock *> q, qbar) = (tPLHc, tPHLc);
    (preset, clear *> q, qbar) = (tPLHpc, tPHLpc);
    $setup(data, posedge clock &&& enable, tSU, notifier);
    $hold(posedge clock, data &&& enable, tHD, notifier);
    $period(posedge clock, tPW, notifier);
    $width(negedge preset, tWPC, 0, notifier);
    $width(negedge clear, tWPC, 0, notifier);
    $recovery(posedge preset, posedge clock, tREC, notifier);
    $recovery(posedge clear, posedge clock, tREC, notifier);
  endspecify
endmodule
module t;
  reg clock = 0, data = 0, preset = 1, clear = 1; wire q, qbar;
  dff u (q, qbar, clock, data, preset, clear);
  initial begin
    // a clean capture: data set up 20 before the clock edge
    #20 data = 1; #20 clock = 1;
    #5.9 `CHK("31.6.clk-to-q-not-yet", q !== 1'b1) #0.2 `CHK("31.6.clk-to-q-rise-6", q === 1'b1)
    #30 clock = 0;
    // a setup violation (data 3 before the edge, limit 10): the notifier forces x
    #10 data = 0; #3 clock = 1; #20;
    `CHK("31.6.setup-violation-q-x", q === 1'bx)
    // the next clean edge restores a known value
    #30 clock = 0; #30 data = 1; #20 clock = 1; #20 `CHK("31.6.recovery-after-violation", q === 1'b1)
    $finish;
  end
endmodule
