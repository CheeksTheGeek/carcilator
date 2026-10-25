// `unconnected_drive pull0 / pull1 drives unconnected inputs of the modules declared under it.
// verilator lint_off PINMISSING
module t;
  wire o_0, o_1;
  wire [3:0] o_w;
  sub_0 s0 (.o_0);
  sub_1 s1 (.o_1);
  subw sw (.o(o_w));
  initial begin #1 $display("%b %b %b", o_0, o_1, o_w); $finish; end
endmodule

`unconnected_drive pull0
module sub_0 (input i, output wire o_0);
  assign o_0 = i;
endmodule

`unconnected_drive pull1
module sub_1 (input i, output wire o_1);
  assign o_1 = i;
endmodule

module subw (input [3:0] i, output wire [3:0] o);
  assign o = i;
endmodule
`nounconnected_drive
