// LRM 21.7.2.1 var_type: parameter, integer, real, realtime, reg and every net type; a uwire is a
// wire; memories and strings are not dumped; a packed struct is one vector.
`timescale 1ns/1ns
module top;
  parameter P = 5;
  localparam [3:0] LP = 4'hA;
  integer i;
  real r;
  realtime rt;
  time tm;
  reg [3:0] rg;
  bit [3:0] bt;
  logic signed [7:0] sg;
  wire w;
  tri tr;
  wand wa;
  wor wo;
  triand tra;
  trior tro;
  tri0 t0;
  tri1 t1;
  supply0 s0;
  supply1 s1;
  trireg trg;
  uwire uw;
  reg [7:0] mem [0:3];
  string str;
  struct packed { logic [3:0] a; logic [3:0] b; } ps;
  assign w = 1'b1;
  assign tr = 1'bz;
  assign wa = 1'b0;
  assign wo = 1'b1;
  assign tra = 1'b1;
  assign tro = 1'b0;
  assign trg = 1'b1;
  assign uw = 1'b1;
  initial begin
    $dumpfile("p_types.vcd");
    i = 7; tm = 64'd9; r = 0.5; rt = 2.5; rg = 4'b1x0z; bt = 5; sg = -2; ps = 8'hA5;
    mem[1] = 1; str = "hi";
    $dumpvars;
    #1 $finish;
  end
endmodule
