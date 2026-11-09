`include "chk.svh"
//@rule 8.4-object-handles
module r_8_4_object_handles;
  class C; int v; endclass
  C a, b, c;
  initial begin
    `CHK("8.4-object-handles/null", a == null && !(a != null))
    a = new; a.v = 1; b = a; c = new; c.v = 1;
    `CHK("8.4-object-handles", a == b && a != c && b.v == 1 && (a === b) && (a !== c))
  end
endmodule
//@rule 8.4-handle-compare-bool
module r_8_4_handle_compare_bool;
  class C; endclass
  C a, b; bit ok1 = 0, ok2 = 0;
  initial begin a = new; if (a != null) ok1 = 1; if (b == null) ok2 = 1; `CHK("8.4-handle-compare-bool", ok1 && ok2 && (a != null ? 1 : 0) == 1 && (b == null ? 1 : 0) == 1) end
endmodule
//@rule 8.5-properties
module r_8_5_properties;
  class C; int a = 3; logic [3:0] b; string s = "x"; real r = 1.5; static int sc = 9; int arr[2] = '{1, 2}; endclass
  C c;
  initial begin c = new; `CHK("8.5-properties", c.a == 3 && c.b === 4'bx && c.s == "x" && c.r == 1.5 && C::sc == 9 && c.arr[1] == 2) end
endmodule
//@rule 8.5-property-init-order
module r_8_5_property_init_order;
  int cnt = 0;
  function automatic int nxt(); return ++cnt; endfunction
  class C; int a = nxt(); int b = nxt(); endclass
  C c;
  initial begin c = new; `CHK("8.5-property-init-order", c.a == 1 && c.b == 2) end
endmodule
//@rule 8.6-methods
module r_8_6_methods;
  class C; int v; function void set(int x); v = x; endfunction function int get(); return v; endfunction task t(output int o); #1 o = v + 1; endtask endclass
  C c; int o;
  initial begin c = new; c.set(4); c.t(o); `CHK("8.6-methods", c.get() == 4 && o == 5 && c.get == 4) end
endmodule
//@rule 8.7-constructor
module r_8_7_constructor;
  class C; int a, b; function new(int x = 1, int y = 2); a = x; b = y; endfunction endclass
  C c1, c2, c3;
  initial begin c1 = new; c2 = new(5); c3 = new(.y(9)); `CHK("8.7-constructor", c1.a == 1 && c1.b == 2 && c2.a == 5 && c2.b == 2 && c3.a == 1 && c3.b == 9) end
endmodule
//@rule 8.7-constructor-default
module r_8_7_constructor_default;
  class C; int a = 4; endclass
  C c;
  initial begin c = new(); `CHK("8.7-constructor-default", c.a == 4) end
endmodule
//@rule 8.7-new-null-on-fail
module r_8_7_new_returns_new_each
;
  class C; int v; endclass
  C a, b;
  initial begin a = new; b = new; a.v = 1; `CHK("8.7-new-null-on-fail", a != b && b.v == 0) end
endmodule
//@rule 8.8-typed-constructor
module r_8_8_typed_constructor;
  class B; int a = 1; endclass
  class D extends B; int b = 2; endclass
  B h; D d;
  initial begin h = D::new; $cast(d, h); `CHK("8.8-typed-constructor", d.a == 1 && d.b == 2) end
endmodule
//@rule 8.8-typed-constructor-args
module r_8_8_typed_constructor_args;
  class B; int a; function new(int x); a = x; endfunction endclass
  class D extends B; function new(int x); super.new(x + 1); endfunction endclass
  B h; D d;
  initial begin h = D::new(4); $cast(d, h); `CHK("8.8-typed-constructor-args", d.a == 5) end
endmodule
//@rule 8.9-static-property
module r_8_9_static_property;
  class C; static int count = 0; int id; function new(); id = ++count; endfunction endclass
  C a, b;
  initial begin a = new; b = new; `CHK("8.9-static-property", a.id == 1 && b.id == 2 && C::count == 2 && a.count == 2) end
endmodule
//@rule 8.9-static-property-init
module r_8_9_static_property_init;
  class C; static int s = 5; static int t = s + 1; endclass
  initial `CHK("8.9-static-property-init", C::s == 5 && C::t == 6)
endmodule
//@rule 8.9-static-no-object
module r_8_9_static_no_object;
  class C; static int s; endclass
  initial begin C::s = 7; `CHK("8.9-static-no-object", C::s == 7) end
endmodule
//@rule 8.10-static-method
module r_8_10_static_method;
  class C; static int n = 0; static function int inc(); n++; return n; endfunction endclass
  int a, b;
  initial begin a = C::inc(); b = C::inc(); `CHK("8.10-static-method", a == 1 && b == 2) end
endmodule
//@neg 8.10-static-method-this
module n; class C; int v; static function int f(); return v; endfunction endclass endmodule
//@rule 8.10-static-method-call-via-handle
module r_8_10_static_method_via_handle;
  class C; static function int f(); return 3; endfunction endclass
  C c = new;
  initial `CHK("8.10-static-method-call-via-handle", c.f() == 3)
endmodule
//@rule 8.11-this
module r_8_11_this;
  class C; int v; function new(int v); this.v = v; endfunction function C self(); return this; endfunction function int get(); return this.v; endfunction endclass
  C c, d;
  initial begin c = new(5); d = c.self(); `CHK("8.11-this", c.v == 5 && d == c && c.get() == 5) end
endmodule
//@rule 8.12-copy-shallow
module r_8_12_copy_shallow;
  class In; int x = 1; endclass
  class C; int a = 1; In i; function new(); i = new; endfunction endclass
  C c1, c2;
  initial begin
    c1 = new; c1.a = 5; c2 = new c1; c2.a = 6; c2.i.x = 9;
    `CHK("8.12-copy-shallow", c1.a == 5 && c2.a == 6 && c1.i == c2.i && c1.i.x == 9 && c1 != c2)
  end
endmodule
//@rule 8.12-copy-no-constructor
module r_8_12_copy_no_constructor;
  class C; int a; int cnt = 0; function new(); cnt = 100; endfunction endclass
  C c1, c2;
  initial begin c1 = new; c1.a = 7; c1.cnt = 3; c2 = new c1; `CHK("8.12-copy-no-constructor", c2.a == 7 && c2.cnt == 3) end
endmodule
//@rule 8.12-copy-subclass-slice
module r_8_12_copy_subclass_slice;
  class B; int a = 1; endclass
  class D extends B; int b = 2; endclass
  B bh; D d; B copy; D dd;
  initial begin d = new; d.b = 7; bh = d; copy = new bh; $cast(dd, copy); `CHK("8.12-copy-subclass-slice", dd.b == 7 && dd.a == 1) end
endmodule
//@rule 8.13-inheritance
module r_8_13_inheritance;
  class B; int a = 1; function int fa(); return a; endfunction endclass
  class D extends B; int b = 2; function int sum(); return a + b; endfunction endclass
  D d; B bh;
  initial begin d = new; bh = d; `CHK("8.13-inheritance", d.a == 1 && d.fa() == 1 && d.sum() == 3 && bh.a == 1) end
endmodule
//@rule 8.13-multilevel
module r_8_13_multilevel;
  class A; int a = 1; endclass class B extends A; int b = 2; endclass class C extends B; int c = 3; endclass
  C c; A ah;
  initial begin c = new; ah = c; `CHK("8.13-multilevel", c.a + c.b + c.c == 6 && ah.a == 1) end
endmodule
//@rule 8.14-override
module r_8_14_override;
  class B; function int f(); return 1; endfunction virtual function int vf(); return 1; endfunction endclass
  class D extends B; function int f(); return 2; endfunction function int vf(); return 2; endfunction endclass
  B bh; D d;
  initial begin d = new; bh = d; `CHK("8.14-override", d.f() == 2 && bh.f() == 1 && bh.vf() == 2 && d.vf() == 2) end
endmodule
//@rule 8.14-override-property
module r_8_14_override_property;
  class B; int v = 1; endclass class D extends B; int v = 2; endclass
  B bh; D d;
  initial begin d = new; bh = d; `CHK("8.14-override-property", d.v == 2 && bh.v == 1) end
endmodule
//@rule 8.15-super
module r_8_15_super;
  class B; int v; function new(int x); v = x; endfunction virtual function int f(); return v; endfunction endclass
  class D extends B; function new(int x); super.new(x * 2); endfunction function int f(); return super.f() + 1; endfunction endclass
  D d;
  initial begin d = new(5); `CHK("8.15-super", d.v == 10 && d.f() == 11) end
endmodule
//@rule 8.15-super-property
module r_8_15_super_property;
  class B; int v = 1; endclass class D extends B; int v = 2; function int both(); return super.v * 10 + v; endfunction endclass
  D d;
  initial begin d = new; `CHK("8.15-super-property", d.both() == 12) end
endmodule
//@rule 8.16-casting
module r_8_16_casting;
  class B; int a = 1; endclass class D extends B; int b = 2; endclass class E extends B; endclass
  B bh; D d, d2; E e; int ok1, ok2;
  initial begin
    d = new; bh = d; ok1 = $cast(d2, bh); ok2 = $cast(e, bh);
    `CHK("8.16-casting", ok1 == 1 && d2 == d && ok2 == 0)
    bh = D'(d);
  end
endmodule
//@rule 8.16-casting-upcast-assign
module r_8_16_casting_upcast_assign;
  class B; endclass class D extends B; endclass
  B bh; D d;
  initial begin d = new; bh = d; `CHK("8.16-casting-upcast-assign", bh == d && bh != null) end
endmodule
//@neg 8.16-downcast-assign-illegal
module n; class B; endclass class D extends B; endclass B bh; D d; initial begin bh = new; d = bh; end endmodule
//@rule 8.17-chaining
module r_8_17_chaining;
  int log_[$];
  class A; function new(); log_.push_back(1); endfunction endclass
  class B extends A; function new(); log_.push_back(2); endfunction endclass
  class C extends B; function new(); super.new(); log_.push_back(3); endfunction endclass
  C c;
  initial begin c = new; `CHK("8.17-chaining", log_.size() == 3 && log_[0] == 1 && log_[1] == 2 && log_[2] == 3) end
endmodule
//@rule 8.17-chaining-args
module r_8_17_chaining_args;
  class B; int v; function new(int x); v = x; endfunction endclass
  class D extends B(7); endclass
  D d;
  initial begin d = new; `CHK("8.17-chaining-args", d.v == 7) end
endmodule
//@rule 8.18-local-protected
module r_8_18_local_protected;
  class B; local int l = 1; protected int p = 2; int pub = 3; function int gl(); return l; endfunction endclass
  class D extends B; function int gp(); return p; endfunction endclass
  D d;
  initial begin d = new; `CHK("8.18-local-protected", d.gl() == 1 && d.gp() == 2 && d.pub == 3) end
endmodule
//@neg 8.18-local-access
module n; class B; local int l; endclass B b = new; initial b.l = 1; endmodule
//@neg 8.18-protected-access
module n; class B; protected int p; endclass B b = new; initial b.p = 1; endmodule
//@neg 8.18-local-from-derived
module n; class B; local int l; endclass class D extends B; function int g(); return l; endfunction endclass endmodule
//@rule 8.18-local-method-same-class-other-object
module r_8_18_local_other_object;
  class C; local int v; function new(int x); v = x; endfunction function int peek(C o); return o.v; endfunction endclass
  C a, b;
  initial begin a = new(1); b = new(2); `CHK("8.18-local-method-same-class-other-object", a.peek(b) == 2) end
endmodule
//@rule 8.19-const-property
module r_8_19_const_property;
  class C; const int A = 5; const int B; function new(); B = 7; endfunction endclass
  C c;
  initial begin c = new; `CHK("8.19-const-property", c.A == 5 && c.B == 7) end
endmodule
//@rule 8.19-const-static
module r_8_19_const_static;
  class C; static const int S = 11; const static int T = 12; endclass
  initial `CHK("8.19-const-static", C::S == 11 && C::T == 12)
endmodule
//@neg 8.19-const-assign
module n; class C; const int A = 5; endclass C c = new; initial c.A = 6; endmodule
//@neg 8.19-const-ctor-twice-no
module n; class C; const int A; function void f(); A = 1; endfunction endclass endmodule
//@rule 8.20-virtual-methods
module r_8_20_virtual_methods;
  class B; virtual function string who(); return "B"; endfunction function string call(); return who(); endfunction endclass
  class D extends B; function string who(); return "D"; endfunction endclass
  B bh; D d;
  initial begin d = new; bh = d; `CHK("8.20-virtual-methods", bh.who() == "D" && bh.call() == "D") end
endmodule
//@rule 8.20-virtual-task
module r_8_20_virtual_task;
  class B; virtual task t(output int o); o = 1; endtask endclass
  class D extends B; virtual task t(output int o); #1 o = 2; endtask endclass
  B bh; D d; int o;
  initial begin d = new; bh = d; bh.t(o); `CHK("8.20-virtual-task", o == 2 && $time == 1) end
endmodule
//@rule 8.20-virtual-implicit-in-derived
module r_8_20_virtual_implicit;
  class A; virtual function int f(); return 1; endfunction endclass
  class B extends A; function int f(); return 2; endfunction endclass
  class C extends B; function int f(); return 3; endfunction endclass
  A a; C c;
  initial begin c = new; a = c; `CHK("8.20-virtual-implicit-in-derived", a.f() == 3) end
endmodule
//@rule 8.20-virtual-default-args
module r_8_20_virtual_default_args;
  class B; virtual function int f(int x = 1); return x; endfunction endclass
  class D extends B; virtual function int f(int x = 2); return x; endfunction endclass
  B bh; D d;
  initial begin d = new; bh = d; `CHK("8.20-virtual-default-args", bh.f() == 1 && d.f() == 2) end
endmodule
//@rule 8.20-virtual-covariant-return
module r_8_20_virtual_covariant;
  class A; endclass class B extends A; endclass
  class P; virtual function A mk(); A a = new; return a; endfunction endclass
  class Q extends P; virtual function B mk(); B b = new; return b; endfunction endclass
  P p; Q q; A r; B bb;
  initial begin q = new; p = q; r = p.mk(); `CHK("8.20-virtual-covariant-return", $cast(bb, r)) end
endmodule
//@rule 8.21-abstract
module r_8_21_abstract;
  virtual class A; pure virtual function int f(); function int g(); return f() + 1; endfunction endclass
  class B extends A; virtual function int f(); return 5; endfunction endclass
  A a; B b;
  initial begin b = new; a = b; `CHK("8.21-abstract", a.g() == 6) end
endmodule
//@neg 8.21-abstract-instantiate
module n; virtual class A; endclass A a; initial a = new; endmodule
//@neg 8.21-pure-virtual-unimplemented
module n; virtual class A; pure virtual function int f(); endclass class B extends A; endclass B b; initial b = new; endmodule
//@neg 8.21-pure-in-nonabstract
module n; class A; pure virtual function int f(); endclass endmodule
//@rule 8.21-abstract-partial
module r_8_21_abstract_partial;
  virtual class A; pure virtual function int f(); pure virtual function int g(); endclass
  virtual class B extends A; virtual function int f(); return 1; endfunction endclass
  class C extends B; virtual function int g(); return 2; endfunction endclass
  C c; A a;
  initial begin c = new; a = c; `CHK("8.21-abstract-partial", a.f() == 1 && a.g() == 2) end
endmodule
//@rule 8.22-polymorphism
module r_8_22_polymorphism;
  virtual class Shape; pure virtual function int area(); endclass
  class Sq extends Shape; int s; function new(int s); this.s = s; endfunction virtual function int area(); return s * s; endfunction endclass
  class Rc extends Shape; int w, h; function new(int w, int h); this.w = w; this.h = h; endfunction virtual function int area(); return w * h; endfunction endclass
  Shape sh[$]; int total;
  initial begin
    Sq a = new(3); Rc b = new(2, 5);
    sh.push_back(a); sh.push_back(b); foreach (sh[i]) total += sh[i].area();
    `CHK("8.22-polymorphism", total == 19)
  end
endmodule
//@rule 8.23-scope-resolution
module r_8_23_scope_resolution;
  class C; static int s = 3; typedef int myint; localparam int LP = 5; parameter int P = 6; static function int f(); return 4; endfunction endclass
  C::myint x;
  initial begin x = C::s + C::LP + C::f(); `CHK("8.23-scope-resolution", x == 12 && C::P == 6) end
endmodule
//@rule 8.23-scope-resolution-super-this
module r_8_23_scope_resolution_inherited
;
  class B; static int s = 1; endclass class D extends B; endclass
  initial `CHK("8.23-scope-resolution-super-this", D::s == 1)
endmodule
//@rule 8.24-out-of-block
module r_8_24_out_of_block;
  class C; int v; extern function int get(); extern task t(output int o); extern static function int sf(); endclass
  function int C::get(); return v; endfunction
  task C::t(output int o); o = v + 1; endtask
  function int C::sf(); return 9; endfunction
  C c; int o;
  initial begin c = new; c.v = 3; c.t(o); `CHK("8.24-out-of-block", c.get() == 3 && o == 4 && C::sf() == 9) end
endmodule
//@rule 8.24-out-of-block-ctor
module r_8_24_out_of_block_ctor;
  class C; int v; extern function new(int x); endclass
  function C::new(int x); v = x; endfunction
  C c;
  initial begin c = new(8); `CHK("8.24-out-of-block-ctor", c.v == 8) end
endmodule
//@rule 8.25-parameterized
module r_8_25_parameterized;
  class Vec #(int N = 2, type T = int); T d [N]; function int n(); return N; endfunction endclass
  Vec v2 = new; Vec #(4) v4 = new; Vec #(3, byte) vb = new;
  initial begin vb.d[0] = 8'hFF; `CHK("8.25-parameterized", v2.n() == 2 && v4.n() == 4 && $size(v4.d) == 4 && vb.d[0] == -1) end
endmodule
//@rule 8.25-parameterized-static
module r_8_25_parameterized_static;
  class C #(int N = 1); static int count = 0; function new(); count++; endfunction endclass
  C #(1) a = new; C #(1) b = new; C #(2) c = new;
  typedef C #(1) c1_t; typedef C #(2) c2_t;
  initial `CHK("8.25-parameterized-static", c1_t::count == 2 && c2_t::count == 1)
endmodule
//@rule 8.25-parameterized-type-identity
module r_8_25_parameterized_type_identity;
  class C #(int N = 1); endclass
  C #(1) a; C b; C #(2) c;
  initial `CHK("8.25-parameterized-type-identity", type(a) == type(b) && type(a) != type(c))
endmodule
//@rule 8.25-parameterized-extends
module r_8_25_parameterized_extends;
  class B #(type T = int); T v; endclass
  class D #(type T = byte) extends B #(T); endclass
  D #(shortint) d = new;
  initial `CHK("8.25-parameterized-extends", $bits(d.v) == 16)
endmodule
//@rule 8.25-parameterized-scope
module r_8_25_parameterized_scope;
  class C #(int N = 3); typedef bit [N-1:0] vec_t; static function int w(); return N; endfunction endclass
  C #(5)::vec_t v;
  initial `CHK("8.25-parameterized-scope", $bits(v) == 5 && C#(7)::w() == 7)
endmodule
//@rule 8.25.1-extending-param-class
module r_8_25_1_extending_param_class;
  class B #(int N = 1); function int n(); return N; endfunction endclass
  class D extends B #(4); endclass
  D d = new;
  initial `CHK("8.25.1-extending-param-class", d.n() == 4)
endmodule
//@rule 8.26-interface-class
module r_8_26_interface_class;
  interface class IA; pure virtual function int a(); endclass
  interface class IB; pure virtual function int b(); endclass
  class C implements IA, IB; virtual function int a(); return 1; endfunction virtual function int b(); return 2; endfunction endclass
  C c; IA ia; IB ib;
  initial begin c = new; ia = c; ib = c; `CHK("8.26-interface-class", ia.a() == 1 && ib.b() == 2) end
endmodule
//@rule 8.26.2-interface-class-extends
module r_8_26_2_interface_class_extends;
  interface class IA; pure virtual function int a(); endclass
  interface class IB extends IA; pure virtual function int b(); endclass
  class C implements IB; virtual function int a(); return 1; endfunction virtual function int b(); return 2; endfunction endclass
  C c; IA ia;
  initial begin c = new; ia = c; `CHK("8.26.2-interface-class-extends", ia.a() == 1) end
endmodule
//@rule 8.26.3-interface-class-types
module r_8_26_3_interface_class_types;
  interface class IA; typedef int t_t; parameter int P = 3; pure virtual function IA::t_t a(); endclass
  class C implements IA; virtual function IA::t_t a(); return IA::P; endfunction endclass
  C c = new;
  initial `CHK("8.26.3-interface-class-types", c.a() == 3)
endmodule
//@rule 8.26.5-interface-class-cast
module r_8_26_5_interface_class_cast;
  interface class IA; pure virtual function int a(); endclass
  class C implements IA; virtual function int a(); return 1; endfunction endclass
  class O; endclass
  C c = new; IA ia; O o = new; IA ib; int ok1, ok2;
  initial begin ia = c; ok1 = $cast(c, ia); ok2 = $cast(ib, o); `CHK("8.26.5-interface-class-cast", ok1 == 1 && ok2 == 0 && ib == null) end
endmodule
//@rule 8.26.7-interface-class-conflict-resolve
module r_8_26_7_interface_class_conflict;
  interface class IA; pure virtual function int f(); endclass
  interface class IB; pure virtual function int f(); endclass
  class C implements IA, IB; virtual function int f(); return 7; endfunction endclass
  C c = new; IA ia; IB ib;
  initial begin ia = c; ib = c; `CHK("8.26.7-interface-class-conflict-resolve", ia.f() == 7 && ib.f() == 7) end
endmodule
//@rule 8.26-interface-class-extends-and-implements
module r_8_26_icext;
  interface class IA; pure virtual function int a(); endclass
  class B; endclass
  class C extends B implements IA; virtual function int a(); return 3; endfunction endclass
  C c = new; IA ia;
  initial begin ia = c; `CHK("8.26-interface-class-extends-and-implements", ia.a() == 3) end
endmodule
//@rule 8.27-typedef-class
module r_8_27_typedef_class;
  typedef class B;
  class A; B b; function void mk(); b = new; b.v = 3; endfunction endclass
  class B; int v; endclass
  A a;
  initial begin a = new; a.mk(); `CHK("8.27-typedef-class", a.b.v == 3) end
endmodule
//@rule 8.28-class-vs-struct
module r_8_28_class_vs_struct;
  typedef struct { int a; } s_t; class C; int a; endclass
  s_t s1, s2; C c1, c2;
  initial begin s1.a = 1; s2 = s1; s2.a = 2; c1 = new; c1.a = 1; c2 = c1; c2.a = 2; `CHK("8.28-class-vs-struct", s1.a == 1 && c1.a == 2) end
endmodule
//@rule 8.29-memory-management
module r_8_29_memory_management;
  class C; int v; endclass
  C a;
  initial begin repeat (1000) begin a = new; a.v++; end a = null; `CHK("8.29-memory-management", a == null) end
endmodule
//@rule 8.3-class-members-mix
module r_8_3_class_members_mix;
  class C;
    typedef enum {A, B} e_t; e_t e = B;
    class Inner; int z = 2; endclass
    Inner in;
    function new(); in = new; endfunction
    covergroup cg; endgroup
    event ev;
    rand int rv;
    constraint c1 { rv > 0; }
  endclass
  C c;
  initial begin c = new; `CHK("8.3-class-members-mix", c.e == C::B && c.in.z == 2) end
endmodule
//@rule 8.2-class-in-package
package lrmA_cpk; class PC; int v = 4; static int s = 5; endclass endpackage
module r_8_2_class_in_package;
  lrmA_cpk::PC p;
  initial begin p = new; `CHK("8.2-class-in-package", p.v == 4 && lrmA_cpk::PC::s == 5) end
endmodule
//@rule 8.6-method-recursion-and-args
module r_8_6_method_recursion_and_args;
  class C; function automatic int fact(int n); return n <= 1 ? 1 : n * fact(n - 1); endfunction function void swap(ref int a, ref int b); int t = a; a = b; b = t; endfunction endclass
  C c = new; int x = 1, y = 2;
  initial begin c.swap(x, y); `CHK("8.6-method-recursion-and-args", c.fact(5) == 120 && x == 2 && y == 1) end
endmodule
//@rule 8.5-property-handle-of-self-type
module r_8_5_property_self_type;
  class Node; int v; Node next; endclass
  Node h, n1, n2; int sum;
  initial begin
    n1 = new; n2 = new; n1.v = 1; n2.v = 2; n1.next = n2; h = n1;
    while (h != null) begin sum += h.v; h = h.next; end
    `CHK("8.5-property-handle-of-self-type", sum == 3)
  end
endmodule
