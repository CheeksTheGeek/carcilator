`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
interface bus_if(input logic clk); logic [3:0] d = 0; endinterface
extern program ep(input logic clk, input logic [3:0] v);
program ep(input logic clk, input logic [3:0] v);
  initial begin @(posedge clk); `CHK("24.3.extern-program", v == 4'd9) end
endprogram
extern program wp(input logic clk, input logic [3:0] v);
program wp(.*);                       // wildcard port connection
  initial begin @(posedge clk); `CHK("24.3.program-dotstar-ports", v == 4'd9) end
endprogram
program ip(bus_if bi);                // interface port
  initial begin @(posedge bi.clk); `CHK("24.3.program-interface-port", bi.d == 4'd9) end
endprogram
program itp(input logic clk);
  int n = 0;
  initial begin
    $exit;                             // the program's own initial: ends it
    n = 1;
  end
  final `CHK("24.7.exit-skips-rest", n == 0)
endprogram
module t;
  logic clk = 0; logic [3:0] v = 9; bit ok = 1;
  bus_if bi(clk); initial bi.d = 9;
  always #5 clk = ~clk;
  ep e(clk, v);
  wp w(.*);
  ip i(bi);
  itp x(clk);
  // $exit outside a program is ignored (24.7: "shall be ignored")
  initial begin #1 $exit; #2 `CHK("24.7.exit-in-module-ignored", 1) end  // the programs end the run at t=5
endmodule
