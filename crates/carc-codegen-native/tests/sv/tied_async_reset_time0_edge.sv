// v9-nvp reducer: an async clear tied to a constant through gate instances (the NVDLA nv_ram_*_logic DFT tie-off shape).
// iverilog: q=0 (the z->0 update at time 0 is a negedge for the parked always), q2=x (plain constant assign: no edge);
// Carcilator default (no time-0 edge on constant-driven nets, docs/divergences.md): x/x; with --x-initial-edge: 0/0.
module and2(input a1, input a2, output z); assign z = a1 & a2; endmodule
module src0(output y); assign y = 1'b0; endmodule
module src1(output y); assign y = 1'b1; endmodule
module r1;
  logic clk = 1'b1;
  logic d = 1'b1;
  wire s0, s1, rst_n, rst_n2;
  src0 u0(.y(s0)); src1 u1(.y(s1));
  and2 ua(.a1(s0), .a2(s1), .z(rst_n));      // NVDLA shape: tied-0 through a gate instance
  assign rst_n2 = 1'b0;                       // plain constant net
  logic q, q2; wire zero = 1'b0;
  always @(posedge zero or negedge rst_n) if (!rst_n) q <= 1'b0; else q <= d;
  always @(posedge zero or negedge rst_n2) if (!rst_n2) q2 <= 1'b0; else q2 <= d;
  initial begin
    #1 $display("t=1 q=%b q2=%b", q, q2);
    #10 $display("t=11 q=%b q2=%b", q, q2);
    $finish;
  end
  always #5 clk = ~clk;
endmodule
