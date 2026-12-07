// R3: Verilog-1995 procedural assign/deassign on a reg (FDCE/FDPE/IDELAYE3/ODELAYE3/BUFGCE_DIV/MMCME4_ADV unisims).
module ff(input C, input CLR, input D, output reg Q);
  always @(CLR) if (CLR) assign Q = 1'b0; else deassign Q;
  always @(posedge C) Q <= D;
endmodule
module tb;
  reg c = 0, clr = 1, d = 1; wire q;
  always #5 c = ~c;
  ff u(.C(c), .CLR(clr), .D(d), .Q(q));
  initial begin #12 clr = 0; #20 $display("q=%b", q); $finish; end
endmodule
