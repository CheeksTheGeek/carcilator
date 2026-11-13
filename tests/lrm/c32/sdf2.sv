`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module dly (input a, output y);
  assign y = a;
  specify (a => y) = 10; endspecify
endmodule
module cnd (input a, input m, output y);
  assign y = a;
  specify
    if (m) (a => y) = 1;
    ifnone (a => y) = 1;
  endspecify
endmodule
module dev (input a, input b, output y, output z);
  assign y = a; assign z = b;
  specify (a => y) = 1; (b => z) = 1; endspecify
endmodule
module tz (input c, input en, output q);
  assign q = en ? c : 1'bz;
  specify (c, en *> q) = 1; endspecify
endmodule
module tc (input clk, input d, output reg n);
  initial n = 0;
  specify $setup(d, posedge clk, 1, n); $hold(posedge clk, d, 1, n); endspecify
endmodule
module tw (input clk, input d, output reg n);
  initial n = 0;
  specify $width(posedge clk, 1, 0, n); $period(posedge clk, 1, n); endspecify
endmodule
module tc2 (input clk, input d, output reg n);
  initial n = 0;
  specify $setuphold(posedge clk, d, 1, 1, n); endspecify
endmodule
module sub (input a, output y);
  dly uh (a, y);
endmodule
module t;
  reg a = 0, m = 0, b = 0, c = 0, en = 1;
  wire ya, yb, yc, yd, ye, ze, qf, yh;
  dly ua (a, ya);  dly ub (a, yb);  dly uc (a, yc);
  cnd ud (a, m, yd);
  dev ue (a, b, ye, ze);
  tz  uf (c, en, qf);
  reg clk = 0, d = 0; wire ng; tc ug (clk, d, ng);
  reg clk2 = 0, d2 = 0; wire nk, nl; tc2 uk (clk2, d2, nk); tc2 ul (clk2, d2, nl);
  reg clkw = 0; wire nw; tw uw (clkw, 1'b0, nw);
  sub us (a, yh);
  // the annotation: sdf2.sdf (typical values), then sdf3.sdf (INCREMENT / ABSOLUTE, 1ps scale)
  initial begin
    $sdf_annotate("sdf2.sdf", t);
    $sdf_annotate("sdf3.sdf", t);
  end
  initial begin  // IOPATH value mapping, min:typ:max, INCREMENT, ABSOLUTE, hierarchical instance (32.4.1, 32.5, 32.6)
    #100 a = 1;
    #2.9; `CHK("32.4.1.ub-typ-rise-not-yet", yb === 1'b0) #0.2; `CHK("32.4.1.ub-typ-rise-3", yb === 1'b1)
    `CHK("32.6.ua-increment-rise-not-yet", ya === 1'b0)
    #1.0 `CHK("32.6.ua-increment-rise-4", ya === 1'b1)
    `CHK("32.4.1.us-uh-not-yet", yh === 1'b0)
    #2.95 `CHK("32.4.1.hierarchical-instance-7", yh === 1'b1)
    `CHK("32.4.1.uc-not-yet", yc === 1'b0)
    #22.9 `CHK("32.6.uc-absolute-30-not-yet", yc === 1'b0)
    #0.2 `CHK("32.6.uc-absolute-30", yc === 1'b1)
    #50 a = 0;
    #5.9; `CHK("32.4.1.ub-typ-fall-not-yet", yb === 1'b1) #0.2; `CHK("32.4.1.ub-typ-fall-6", yb === 1'b0)
    `CHK("32.6.ua-increment-fall-not-yet", ya === 1'b1)
    #1.0 `CHK("32.6.ua-increment-fall-7", ya === 1'b0)
  end
  initial begin  // COND / CONDELSE (32.4.1)
    #300 m = 1; a = 1; #4.9; `CHK("32.4.1.cond-not-yet", yd === 1'b0) #0.2; `CHK("32.4.1.cond-5", yd === 1'b1)
    #50 m = 0; a = 0; #8.9; `CHK("32.4.1.condelse-not-yet", yd === 1'b1) #0.2; `CHK("32.4.1.condelse-9", yd === 1'b0)
  end
  initial begin  // DEVICE (32.4.1)
    #500 a = 1; b = 1; #3.9; `CHK("32.4.1.device-not-yet", ye === 1'b0 && ze === 1'b0)
    #0.2 `CHK("32.4.1.device-4", ye === 1'b1 && ze === 1'b1)
  end
  initial begin  // six values, Table 32-4: 20 10 30 15 25 40 on the path c => q
    #700 c = 1; #19.9; `CHK("32.8.t01-not-yet", qf === 1'b0) #0.2; `CHK("32.8.t01-v1", qf === 1'b1)
    #50 c = 0; #9.9; `CHK("32.8.t10-not-yet", qf === 1'b1) #0.2; `CHK("32.8.t10-v2", qf === 1'b0)
    #50 c = 1'bx; #19.9; `CHK("32.8.t0x-min-v1-v3-not-yet", qf === 1'b0) #0.2; `CHK("32.8.t0x-min-v1-v3", qf === 1'bx)
    #50 c = 0; #39.9; `CHK("32.8.tx0-max-v2-v6-not-yet", qf === 1'bx) #0.2; `CHK("32.8.tx0-max-v2-v6", qf === 1'b0)
  end
  initial begin  // SETUP / HOLD (Table 32-2): setup limit 4, hold limit 3
    #1000 d = 1; #1 clk = 1; #0.001; `CHK("32.4.2.setup-annotated-violation", ng === 1'b1)   // d 1 before the edge: inside 4
    #20 clk = 0; #10 d = 0; #3 clk = 1; #0.001; `CHK("32.4.2.setup-3-inside-annotated-4", ng === 1'b0)
    #20 clk = 0; #10 d = 1; #4 clk = 1; #0.001; `CHK("32.4.2.setup-at-annotated-limit", ng === 1'b0)
    #2.5 d = 0; #0.001; `CHK("32.4.2.hold-annotated-violation", ng === 1'b1)         // 2.5 after the edge: inside 3
  end
  initial begin  // SETUPHOLD on all tc2 instances through the wildcard INSTANCE (32.4.2, 32.4.1)
    #1300 d2 = 1; #4 clk2 = 1; #0.001; `CHK("32.4.2.wildcard-setuphold-setup", nk === 1'b1 && nl === 1'b1)
    #20 clk2 = 0; #10 clk2 = 1; #5 d2 = 0; #0.001; `CHK("32.4.2.wildcard-setuphold-hold", nk === 1'b0 && nl === 1'b0)
  end
  initial begin  // WIDTH / PERIOD
    #1500 clkw = 1; #5 clkw = 0; #0.001; `CHK("32.4.2.width-annotated-violation", nw === 1'b1)
    #10 clkw = 1; #0.001; `CHK("32.4.2.period-annotated-violation", nw === 1'b0)
  end
  initial #2000 $finish;
endmodule
