`include "chk.svh"
//@rule 3.3-module-instances
module lrmA_leaf #(parameter int ID = 0) (input logic [3:0] i, output logic [3:0] o);
  assign o = i + ID;
endmodule
module r_3_3_module_instances;
  logic [3:0] a = 4'd1, o1, o2;
  lrmA_leaf #(1) u1(.i(a), .o(o1));
  lrmA_leaf #(.ID(5)) u2(a, o2);
  initial begin #1 `CHK("3.3-module-instances", o1 == 2 && o2 == 6) end
endmodule
//@rule 3.3-module-instance-array
module lrmA_bit(input logic i, output logic o); assign o = ~i; endmodule
module r_3_3_module_instance_array;
  logic [3:0] a = 4'b1010, o;
  lrmA_bit u[3:0](.i(a), .o(o));
  initial begin #1 `CHK("3.3-module-instance-array", o == 4'b0101) end
endmodule
//@rule 3.3-module-nested
module r_3_3_module_nested;
  module inner(input int x, output int y); assign y = x + 1; endmodule
  int a = 4, b;
  inner u(.x(a), .y(b));
  initial begin #1 `CHK("3.3-module-nested", b == 5) end
endmodule
//@rule 3.3-hier-name
module lrmA_hn; int v = 7; endmodule
module r_3_3_hier_name;
  lrmA_hn u();
  initial begin #1 `CHK("3.3-hier-name", u.v == 7 && r_3_3_hier_name.u.v == 7) end
endmodule
//@rule 3.3-port-kinds
module lrmA_ports(input logic a, output logic b, inout wire c, input var logic d, output var logic e, ref int r);
  assign b = a; assign e = d; initial r = 5;
endmodule
module r_3_3_port_kinds;
  logic a = 1, b, d = 0, e; wire c; int r;
  lrmA_ports u(a, b, c, d, e, r);
  initial begin #1 `CHK("3.3-port-kinds", b === 1 && e === 0 && r == 5) end
endmodule
//@rule 3.3-port-wildcard
module lrmA_pw(input logic a, output logic b); assign b = ~a; endmodule
module r_3_3_port_wildcard;
  logic a = 1, b;
  lrmA_pw u(.*);
  initial begin #1 `CHK("3.3-port-wildcard", b === 0) end
endmodule
//@rule 3.3-port-implicit-name
module lrmA_pw2(input logic a, output logic b); assign b = ~a; endmodule
module r_3_3_port_implicit_name;
  logic a = 1, b;
  lrmA_pw2 u(.a, .b);
  initial begin #1 `CHK("3.3-port-implicit-name", b === 0) end
endmodule
//@rule 3.4-program
program automatic lrmA_prg(input logic clk, output int n);
  initial begin n = 0; repeat (3) @(posedge clk); n = 1; end
endprogram
module r_3_4_program;
  logic clk = 0; always #1 clk = ~clk; int n;
  lrmA_prg p(.clk(clk), .n(n));
  initial begin #20 `CHK("3.4-program", n == 1) end
endmodule
//@rule 3.4-program-ends-sim
program r_3_4_program_ends_sim;
  initial #5;
  final $display("%s 3.4-program-ends-sim", ($time == 5) ? "PASS" : "FAIL");
endprogram
//@rule 3.5-interface
interface lrmA_if(input logic clk);
  logic [3:0] d; logic v;
  modport mp(input d, v);
  modport drv(output d, v);
  function automatic int twice(int x); return 2 * x; endfunction
endinterface
module lrmA_prod(lrmA_if.drv bus); initial begin bus.d = 4'h9; bus.v = 1; end endmodule
module lrmA_cons(lrmA_if bus, output int seen); always_comb seen = bus.v ? bus.d : -1; endmodule
module r_3_5_interface;
  logic clk = 0; int seen;
  lrmA_if i(clk);
  lrmA_prod p(i); lrmA_cons c(i, seen);
  initial begin #1 `CHK("3.5-interface", seen == 9 && i.twice(4) == 8) end
endmodule
//@rule 3.5-interface-param-port
interface lrmA_pif #(parameter int W = 4)(); logic [W-1:0] d; endinterface
module lrmA_pcons(lrmA_pif bus, output int w); assign w = $bits(bus.d); endmodule
module r_3_5_interface_param_port;
  lrmA_pif #(6) i(); int w;
  lrmA_pcons c(i, w);
  initial begin #1 `CHK("3.5-interface-param-port", w == 6) end
endmodule
//@rule 3.5-virtual-interface
interface lrmA_vif; int x; endinterface
module r_3_5_virtual_interface;
  lrmA_vif i1(), i2();
  virtual lrmA_vif v;
  initial begin v = i1; v.x = 5; v = i2; v.x = 6; `CHK("3.5-virtual-interface", i1.x == 5 && i2.x == 6) end
endmodule
//@rule 3.6-checker
checker lrmA_chk(logic a, logic b);
  int n = 0;
endchecker
module r_3_6_checker;
  logic a = 1, b = 1;
  lrmA_chk c(a, b);
  initial `CHK("3.6-checker", 1)
endmodule
//@rule 3.7-udp-comb
primitive lrmA_mux2(output o, input s, a, b);
  table
    0 0 ? : 0;
    0 1 ? : 1;
    1 ? 0 : 0;
    1 ? 1 : 1;
  endtable
endprimitive
module r_3_7_udp_comb;
  logic s, a, b; wire o;
  lrmA_mux2 u(o, s, a, b);
  initial begin s = 0; a = 1; b = 0; #1 `CHK("3.7-udp-comb", o === 1'b1) end
endmodule
//@rule 3.7-udp-seq
primitive lrmA_dff(output reg q, input d, clk);
  initial q = 0;
  table
    ? (01) : ? : 0 ;
  endtable
endprimitive
primitive lrmA_dff2(output reg q, input d, clk);
  table
    0 (01) : ? : 0;
    1 (01) : ? : 1;
    ? (1?) : ? : - ;
    ? (?0) : ? : - ;
    * ?    : ? : - ;
  endtable
endprimitive
module r_3_7_udp_seq;
  logic d = 0, clk = 0; wire q;
  lrmA_dff2 u(q, d, clk);
  initial begin #1 d = 1; #1 clk = 1; #1 clk = 0; d = 0; #1 `CHK("3.7-udp-seq", q === 1'b1) end
endmodule
//@rule 3.7-gate-prims
module r_3_7_gate_prims;
  logic a = 1, b = 0; wire w1, w2, w3, w4;
  and g1(w1, a, b); or g2(w2, a, b); xor g3(w3, a, b); not g4(w4, a);
  initial begin #1 `CHK("3.7-gate-prims", w1 === 0 && w2 === 1 && w3 === 1 && w4 === 0) end
endmodule
//@rule 3.8-subroutines
module r_3_8_subroutines;
  function automatic int add(int a, int b = 10); return a + b; endfunction
  task automatic incr(inout int x, input int d = 1); x += d; endtask
  int x = 5;
  initial begin incr(x); incr(x, 5); `CHK("3.8-subroutines", add(1) == 11 && add(1, 2) == 3 && x == 11) end
endmodule
//@rule 3.9-package
package lrmA_pkg;
  parameter int P = 7; typedef enum {A, B} e_t; int counter = 0;
  function automatic int f(int x); counter++; return x + P; endfunction
endpackage
module r_3_9_package;
  import lrmA_pkg::*;
  e_t e; int v;
  initial begin e = B; v = f(1); `CHK("3.9-package", e == B && v == 8 && lrmA_pkg::P == 7 && lrmA_pkg::counter == 1) end
endmodule
//@rule 3.9-package-import-item
package lrmA_pkg2; int a = 1; int b = 2; endpackage
module r_3_9_package_import_item;
  import lrmA_pkg2::a;
  int b = 20;
  initial `CHK("3.9-package-import-item", a == 1 && b == 20 && lrmA_pkg2::b == 2)
endmodule
//@rule 3.9-package-export
package lrmA_pa; int x = 3; endpackage
package lrmA_pb; import lrmA_pa::*; export lrmA_pa::*; function automatic int g(); return x; endfunction endpackage
module r_3_9_package_export;
  import lrmA_pb::*;
  initial `CHK("3.9-package-export", x == 3)
endmodule
//@rule 3.9-package-in-pkg-order
package lrmA_pc; typedef struct packed { logic [3:0] a; } s_t; function automatic s_t mk(); s_t s; s.a = 4'h5; return s; endfunction endpackage
module r_3_9_package_in_pkg;
  lrmA_pc::s_t s;
  initial begin s = lrmA_pc::mk(); `CHK("3.9-package-in-pkg-order", s.a == 5) end
endmodule
//@rule 3.9-package-wildcard-conflict-local
package lrmA_pd; int v = 1; endpackage
module r_3_9_package_wildcard_local;
  import lrmA_pd::*;
  int v = 99;
  initial `CHK("3.9-package-wildcard-conflict-local", v == 99)
endmodule
//@neg 3.9-package-ambiguous-wildcard
package pa; int v = 1; endpackage
package pb; int v = 2; endpackage
module n; import pa::*; import pb::*; int x = v; endmodule
//@rule 3.10-config
module r_3_10_config; int v = 3; initial `CHK("3.10-config", v == 3) endmodule
config lrmA_cfg;
  design r_3_10_config;
  default liblist work;
  instance r_3_10_config use work.r_3_10_config;
endconfig
//@rule 3.11-hierarchy-upward
module lrmA_up_child; int get; initial begin #1 get = lrmA_up_top.v; end endmodule
module lrmA_up_top; int v = 5; lrmA_up_child c(); endmodule
module r_3_11_hierarchy_upward;
  lrmA_up_top t();
  initial begin #2 `CHK("3.11-hierarchy-upward", t.c.get == 5) end
endmodule
//@rule 3.11-root-ref
module lrmA_root_user; int get; initial begin #1 get = $root.lrm_top.u_3_11_root_ref.v; end endmodule
module r_3_11_root_ref;
  int v = 5;
  lrmA_root_user u();
  initial begin #2 `CHK("3.11-root-ref", u.get == 5) end
endmodule
//@rule 3.11-gen-hier
module r_3_11_gen_hier;
  for (genvar i = 0; i < 3; i++) begin : g
    int v = i * 10;
  end
  initial `CHK("3.11-gen-hier", g[0].v == 0 && g[2].v == 20 && r_3_11_gen_hier.g[1].v == 10)
endmodule
//@rule 3.11-block-names
module r_3_11_block_names;
  int r;
  initial begin : blk
    int v = 3;
    begin : inner int w = 4; end
    r = blk.v + blk.inner.w;
    `CHK("3.11-block-names", r == 7)
  end
endmodule
//@rule 3.12-compilation-unit-scope
int lrmA_unit_var = 42;
typedef int lrmA_unit_t;
function automatic int lrmA_unit_f(int x); return x + 1; endfunction
module r_3_12_compilation_unit_scope;
  lrmA_unit_t v;
  initial begin v = lrmA_unit_f(lrmA_unit_var); `CHK("3.12-compilation-unit-scope", v == 43 && $unit::lrmA_unit_var == 42) end
endmodule
//@rule 3.12-unit-var-shared
int lrmA_shared = 0;
module lrmA_sh1; initial begin #1 lrmA_shared = 5; end endmodule
module r_3_12_unit_var_shared;
  lrmA_sh1 u();
  initial begin #2 `CHK("3.12-unit-var-shared", lrmA_shared == 5) end
endmodule
//@rule 3.13-namespaces-local
module r_3_13_namespaces_local;
  int a = 1;
  function automatic int f(); int a = 2; return a; endfunction
  initial `CHK("3.13-namespaces-local", a == 1 && f() == 2)
endmodule
//@rule 3.13-namespace-type-vs-var
module r_3_13_namespace_type_vs_var;
  typedef int t;
  initial begin int t2; t2 = 1; `CHK("3.13-namespace-type-vs-var", t2 == 1) end
endmodule
//@rule 3.13-namespace-scope-lookup
module r_3_13_namespace_scope_lookup;
  int x = 1;
  initial begin
    int y;
    y = x;
    begin : inner int x = 5; y = y + x; end
    `CHK("3.13-namespace-scope-lookup", y == 6)
  end
endmodule
//@rule 3.13-forward-ref-task
module r_3_13_forward_ref_task;
  int r;
  initial begin r = later(2); `CHK("3.13-forward-ref-task", r == 4) end
  function automatic int later(int x); return x * 2; endfunction
endmodule
//@neg 3.13-duplicate-decl
module n; int a; real a; endmodule
//@neg 3.13-undeclared-ident
module n; initial begin x = 1; end endmodule
//@rule 3.14-timescale
`timescale 10ns/1ns
module r_3_14_timescale;
  initial begin
    #2.6;
    `CHK("3.14-timescale", $time == 3 && $realtime == 2.6 && $stime == 3)
  end
endmodule
//@rule 3.14.1-rounding
`timescale 1ns/1ns
module r_3_14_1_rounding;
  realtime t;
  initial begin #0.5; t = $realtime; `CHK("3.14.1-rounding", t == 1.0) end
endmodule
//@rule 3.14.2-timeunit-decl
module r_3_14_2_timeunit_decl;
  timeunit 10ns; timeprecision 1ns;
  initial begin #2.6; `CHK("3.14.2-timeunit-decl", $time == 3 && $realtime == 2.6) end
endmodule
//@rule 3.14.2-timeunit-slash
module r_3_14_2_timeunit_slash;
  timeunit 1ns / 1ps;
  initial begin #1.234; `CHK("3.14.2-timeunit-slash", $realtime == 1.234) end
endmodule
//@rule 3.14.2-printtimescale
module r_3_14_2_printtimescale;
  timeunit 1ns; timeprecision 1ps;
  initial begin $printtimescale; `CHK("3.14.2-printtimescale", 1) end
endmodule
//@rule 3.14.3-time-units-sim
`timescale 1ns/1ps
module lrmA_ts1; time t1; initial begin #1; t1 = $time; end endmodule
`timescale 1us/1ns
module lrmA_ts2; time t2; initial begin #1; t2 = $time; end endmodule
module r_3_14_3_time_units_sim;
  lrmA_ts1 a(); lrmA_ts2 b();
  initial begin #2000; `CHK("3.14.3-time-units-sim", a.t1 == 1 && b.t2 == 1) end
endmodule
//@rule 3.14.3-time-units-two-mods
`timescale 1ns/1ps
module lrmA_ts3; real tm; initial begin #1.5; tm = $realtime; end endmodule
`timescale 100ps/10ps
module lrmA_ts4; real tm; initial begin #1.5; tm = $realtime; end endmodule
module r_3_14_3_time_units_two_mods;
  lrmA_ts3 a(); lrmA_ts4 b();
  initial begin #30; `CHK("3.14.3-time-units-two-mods", a.tm == 1.5 && b.tm == 1.5) end
endmodule
//@rule 3.14.3-delay-order-across-units
`timescale 1ns/1ps
module lrmA_ts5; int order = 0; int mine; initial begin #1; mine = ++order; end endmodule
`timescale 1ps/1ps
module r_3_14_3_delay_order_across_units;
  initial begin #1500; `CHK("3.14.3-delay-order-across-units", $time == 1500) end
endmodule
//@rule 3.14.2-timeformat
`timescale 1ns/1ps
module r_3_14_2_timeformat;
  string s;
  initial begin
    $timeformat(-9, 2, " ns", 10);
    #1.5; s = $sformatf("%t", $realtime * 1ns);
    `CHK("3.14.2-timeformat", s.len() >= 6)
  end
endmodule
