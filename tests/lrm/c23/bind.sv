`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module target #(parameter int W = 3) (input logic clk); int val = 7; logic [W-1:0] bus = '1; endmodule
module checker_m #(parameter int WW = 1) (input logic clk, input int v, input logic [WW-1:0] b);
  int seen = 0;
  always @(posedge clk) seen++;
endmodule
module other; int val = 99; endmodule
bind target checker_m #(.WW(W)) bchk (.clk(clk), .v(val), .b(bus));
module t;
  logic clk = 0;
  target #(.W(5)) t0 (.clk(clk));
  target t1 (.clk(clk));
  other o();
  bind other checker_m #(.WW(2)) ochk (.clk(1'b0), .v(val), .b(2'b01));
  always #5 clk = ~clk;
  initial begin
    #22;
    `CHK("23.11.bind-module-all-instances-t0", t0.bchk.seen >= 2)
    `CHK("23.11.bind-module-all-instances-t1", t1.bchk.seen >= 2)
    `CHK("23.11.bind-param-from-target-scope", t0.bchk.WW == 5 && t1.bchk.WW == 3)
    `CHK("23.11.bind-port-hier-expr", t0.bchk.v == 7)
    `CHK("23.11.bind-bind-in-module-scope", o.ochk.v == 99)
    $finish;
  end
endmodule
