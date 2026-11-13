`include "chk.svh"
//@rule 6.3-four-state
module r_6_3_four_state;
  logic a; reg [1:0] b; wire c; integer i; bit d; int j;
  initial begin
    #1;
    `CHK("6.3-four-state", a === 1'bx && b === 2'bxx && c === 1'bz && i === 32'bx && d === 1'b0 && j == 0)
  end
endmodule
//@rule 6.3.2-xz-to-2state
module r_6_3_2_xz_to_2state;
  bit [3:0] a; int i; logic [3:0] l;
  initial begin
    l = 4'b1x0z; a = l; i = l;
    `CHK("6.3.2-xz-to-2state", a === 4'b1000 && i === 32'sd8)
  end
endmodule
//@rule 6.5-var-vs-net
module r_6_5_var_vs_net;
  wire w; logic v; logic u;
  assign w = 1'b1;
  assign v = 1'b0;
  initial begin
    u = 1; u = 0;
    #1 `CHK("6.5-var-vs-net", w === 1'b1 && v === 1'b0 && u === 1'b0)
  end
endmodule
//@neg 6.5-var-multi-cont
module n; logic v; assign v = 1; assign v = 0; endmodule
//@neg 6.5-var-cont-and-proc
module n; logic v; assign v = 1; initial v = 0; endmodule
//@neg 6.5-var-cont-and-always
module n; logic v; assign v = 1; always @* v = 0; endmodule
//@rule 6.5-var-multi-proc
module r_6_5_var_multi_proc;
  logic v;
  initial v = 1;
  initial #1 v = 0;
  initial #2 `CHK("6.5-var-multi-proc", v === 1'b0)
endmodule
//@rule 6.6.1-wire-resolve
module r_6_6_1_wire_resolve;
  wire a, b, c, d, e;
  assign a = 1'b1; assign a = 1'b0;
  assign b = 1'b1; assign b = 1'bz;
  assign c = 1'bz; assign c = 1'bz;
  assign d = 1'b1; assign d = 1'b1;
  assign e = 1'b0; assign e = 1'bx;
  initial begin #1 `CHK("6.6.1-wire-resolve", a === 1'bx && b === 1'b1 && c === 1'bz && d === 1'b1 && e === 1'bx) end
endmodule
//@rule 6.6.1-tri
module r_6_6_1_tri;
  tri t; wire w;
  assign t = 1'b0; assign t = 1'bz;
  initial begin #1 `CHK("6.6.1-tri", t === 1'b0) end
endmodule
//@rule 6.6.2-uwire
module r_6_6_2_uwire;
  uwire u;
  assign u = 1'b1;
  initial begin #1 `CHK("6.6.2-uwire", u === 1'b1) end
endmodule
//@neg 6.6.2-uwire-two-drivers
module n; uwire u; assign u = 1'b1; assign u = 1'b0; endmodule
//@rule 6.6.3-wand-wor
module r_6_6_3_wand_wor;
  wand a; wor b; triand c; trior d;
  assign a = 1'b1; assign a = 1'b0;
  assign b = 1'b1; assign b = 1'b0;
  assign c = 1'b1; assign c = 1'bz;
  assign d = 1'b0; assign d = 1'bz;
  wand e; assign e = 1'bz; assign e = 1'b1;
  wor f; assign f = 1'bx; assign f = 1'b1;
  initial begin #1 `CHK("6.6.3-wand-wor", a === 1'b0 && b === 1'b1 && c === 1'b1 && d === 1'b0 && e === 1'b1 && f === 1'b1) end
endmodule
//@rule 6.6.4-trireg
module r_6_6_4_trireg;
  trireg t; reg en, d;
  assign t = en ? d : 1'bz;
  initial begin
    en = 1; d = 1; #1;
    en = 0; #1;
    `CHK("6.6.4-trireg", t === 1'b1)
  end
endmodule
//@rule 6.6.4-trireg-init
module r_6_6_4_trireg_init;
  trireg t; trireg (small) s;
  initial begin #1 `CHK("6.6.4-trireg-init", t === 1'bx && s === 1'bx) end
endmodule
//@rule 6.6.5-tri0-tri1
module r_6_6_5_tri0_tri1;
  tri0 a; tri1 b; tri0 c; tri1 d;
  assign c = 1'b1; assign d = 1'b0;
  initial begin #1 `CHK("6.6.5-tri0-tri1", a === 1'b0 && b === 1'b1 && c === 1'b1 && d === 1'b0) end
endmodule
//@rule 6.6.6-supply
module r_6_6_6_supply;
  supply0 g; supply1 p; wire w;
  assign w = p;
  initial begin #1 `CHK("6.6.6-supply", g === 1'b0 && p === 1'b1 && w === 1'b1) end
endmodule
//@rule 6.6.7-nettype
module r_6_6_7_nettype;
  typedef struct { real v; } rv_t;
  function automatic rv_t rsum(input rv_t drivers[]);
    rsum.v = 0; foreach (drivers[i]) rsum.v += drivers[i].v;
  endfunction
  nettype rv_t rnet with rsum;
  rnet n;
  assign n = '{v: 1.5};
  assign n = '{v: 2.0};
  initial begin #1 `CHK("6.6.7-nettype", n.v == 3.5) end
endmodule
//@rule 6.6.7-nettype-simple
module r_6_6_7_nettype_simple;
  nettype real rnet2;
  rnet2 n; 
  assign n = 4.25;
  initial begin #1 `CHK("6.6.7-nettype-simple", n == 4.25) end
endmodule
//@rule 6.7-net-init-delay
module r_6_7_net_init_delay;
  logic a; wire #5 w = a; wire x = 1'b1; wire [3:0] v = 4'hA;
  initial begin
    a = 0; #1 a = 1; #3;
    `CHK("6.7-net-init-delay", w !== 1'b1 && x === 1'b1 && v === 4'hA)
  end
  initial begin #7 if (w !== 1'b1) $display("FAIL 6.7-net-delay-late"); end
endmodule
//@rule 6.7-net-delay-propagate
module r_6_7_net_delay_propagate;
  logic a; wire #5 w = a; time t_rise;
  initial begin a = 0; #10 a = 1; #4 t_rise = (w === 1'b1); #2 `CHK("6.7-net-delay-propagate", t_rise == 0 && w === 1'b1) end
endmodule
//@rule 6.7.1-decl-assign
module r_6_7_1_decl_assign;
  wire [7:0] a = 8'h12, b = a + 1;
  wand w = 1'b1;
  initial begin #1 `CHK("6.7.1-decl-assign", a === 8'h12 && b === 8'h13 && w === 1'b1) end
endmodule
//@rule 6.8-var-init
module r_6_8_var_init;
  int a = 5; logic [3:0] b = 4'hA; real r = 1.5; string s = "hi"; byte c = -1; logic l = 1'bz;
  initial begin `CHK("6.8-var-init", a == 5 && b == 4'hA && r == 1.5 && s == "hi" && c == -1 && l === 1'bz) end
endmodule
//@rule 6.8-var-init-time0
module r_6_8_var_init_time0;
  int a = 5; int ev = 0;
  always @(a) ev++;
  initial begin #1 `CHK("6.8-var-init-time0", ev == 0 && a == 5) end
endmodule
//@rule 6.8-var-keyword
module r_6_8_var_keyword;
  var a; var [3:0] b; var int c; var logic signed [7:0] d;
  initial begin a = 1; b = 4'hF; c = 3; d = -2; `CHK("6.8-var-keyword", a === 1'b1 && b === 4'hF && c == 3 && d == -2) end
endmodule
//@rule 6.9.1-vector-dirs
module r_6_9_1_vector_dirs;
  logic [7:0] a; logic [0:7] b; logic [3:-4] c;
  initial begin
    a = 8'b1000_0001; b = 8'b1000_0001; c = 8'b1100_0000;
    `CHK("6.9.1-vector-dirs", a[7] == 1 && a[0] == 1 && b[0] == 1 && b[7] == 1 && b[1] == 0 && c[3] == 1 && c[2] == 1 && c[-4] == 0 && $left(b) == 0 && $right(b) == 7 && $left(c) == 3 && $right(c) == -4)
  end
endmodule
//@rule 6.9.2-vectored-scalared
module r_6_9_2_vectored_scalared;
  wire scalared [7:0] a; wire vectored [3:0] b;
  assign a = 8'h5A; assign b = 4'hC;
  initial begin #1 `CHK("6.9.2-vectored-scalared", a === 8'h5A && b === 4'hC && a[1] === 1'b1) end
endmodule
//@rule 6.10-implicit-net
module r_6_10_implicit_net;
  logic a;
  assign imp = a;
  initial begin a = 1; #1 `CHK("6.10-implicit-net", imp === 1'b1) end
endmodule
//@rule 6.10-implicit-port-net
module lrmA_sub6(input logic i, output logic o); assign o = i; endmodule
module r_6_10_implicit_port_net;
  logic a;
  lrmA_sub6 u(.i(a), .o(imp2));
  initial begin a = 1; #1 `CHK("6.10-implicit-port-net", imp2 === 1'b1) end
endmodule
//@neg 6.10-default-nettype-none
`default_nettype none
module n; logic a; assign imp = a; endmodule
`default_nettype wire
//@rule 6.10-implicit-width1
module r_6_10_implicit_width1;
  logic [7:0] a;
  assign imp3 = a;
  initial begin a = 8'hFE; #1 `CHK("6.10-implicit-width1", imp3 === 1'b0) end
endmodule
//@rule 6.7.2-general
module r_6_7_2_general;
  typedef struct { real v; } T;
  function automatic T Tsum(input T driver[]);
    Tsum.v = 0; foreach (driver[i]) Tsum.v += driver[i].v;
  endfunction
  nettype T wT;
  nettype T wTsum with Tsum;
  typedef real TR[3];
  nettype TR wTR;
  wT w1; wT w2[4]; wTsum w3; wTsum w4[2]; wTR w5;
  assign w1 = '{v: 1.0};
  assign w2 = '{'{v: 0.0}, '{v: 1.0}, '{v: 2.5}, '{v: 0.0}};
  assign w3 = '{v: 1.5}; assign w3 = '{v: 2.0};
  assign w4 = '{'{v: 0.0}, '{v: 4.5}};
  assign w5 = '{1.0, 2.0, 3.0};
  initial begin
    #1 `CHK("6.7.2-general", w1.v == 1.0 && w2[2].v == 2.5 && w3.v == 3.5 && w4[1].v == 4.5 && w5[1] == 2.0)
  end
endmodule
//@rule 6.7.3-general
module r_6_7_3_general;
  typedef struct { real v = 7.0; int n; } S;
  function automatic S sum(input S d[]);
    sum.v = 100.0 + d.size(); sum.n = d.size();
  endfunction
  nettype S wS;
  nettype S wSsum with sum;
  nettype logic [3:0] wL;
  wS a; wSsum b; wL l;
  initial begin
    `CHK("6.7.3-general", a.v == 7.0 && a.n == 0 && b.v == 100.0 && b.n == 0 && l === 4'bxxxx)
  end
endmodule
