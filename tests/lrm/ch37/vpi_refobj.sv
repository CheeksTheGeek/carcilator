interface ifc;
  logic [3:0] d;
  modport mp (input d);
endinterface
module rmod (ref logic [2:0] r, ifc i, ifc.mp m);
  initial r[0] = 1'b0;
endmodule
module inner (ifc q);
endmodule
module pass (ifc pi);
  inner sub (pi);
endmodule
module t;
  logic [2:0] a;
  ifc bi ();
  rmod u1 (a, bi, bi);
  pass pt (bi);
  (* mark = "x" *) logic attr_v;
  initial #1 $finish;
endmodule
