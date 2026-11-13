interface ifc;
  logic [3:0] d;
  modport mp (input d);
endinterface
module rmod (ref logic [2:0] r, ifc i, ifc.mp m);
  initial r[0] = 1'b0;
endmodule
module t;
  logic [2:0] a;
  ifc bi ();
  rmod u1 (a, bi, bi);
  (* mark = "x" *) logic attr_v;
  initial #1 $finish;
endmodule
