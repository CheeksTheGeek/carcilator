`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module chk (input clk, input d, input rst, output reg ntf_setup, ntf_hold, ntf_rec, ntf_rem, ntf_width, ntf_period, ntf_skew, ntf_nochg);
  initial begin ntf_setup = 0; ntf_hold = 0; ntf_rec = 0; ntf_rem = 0; ntf_width = 0; ntf_period = 0; ntf_skew = 0; ntf_nochg = 0; end
  specify
    $setup(d, posedge clk, 3, ntf_setup);
    $hold(posedge clk, d, 2, ntf_hold);
    $recovery(posedge rst, posedge clk, 4, ntf_rec);
    $removal(posedge rst, posedge clk, 1, ntf_rem);
    $width(posedge clk, 5, 0, ntf_width);
    $period(posedge clk, 12, ntf_period);
    $skew(posedge clk, posedge rst, 2, ntf_skew);
  endspecify
endmodule
module t;
  reg clk = 0, d = 0, rst = 0; wire s, h, rc, rm, w, p, sk, nc;
  chk u (clk, d, rst, s, h, rc, rm, w, p, sk, nc);
  initial begin
    #10 d = 1;         // 2 ns before the clk edge at 12: setup(3) violated
    #2 clk = 1;
    #0.001;            // the violation is reported in the time step of the edge; let it propagate
    `CHK("31.3.setup-violation-notifier-toggles", s === 1'b1)
    #1 d = 0;          // 1 ns after the edge: hold(2) violated
    #0.1;
    `CHK("31.3.hold-violation-notifier-toggles", h === 1'b1)
    #20 clk = 0;
    $finish;
  end
endmodule
