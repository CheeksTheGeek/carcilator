`include "chk.svh"
//@rule 8.30.2-weak-new
module r_8_30_2_weak_new;
  class C; int v = 3; endclass
  C o; weak_reference #(C) w;
  initial begin o = new; w = new(o); `CHK("8.30.2-weak-new", w != null) end
endmodule
//@rule 8.30.3-weak-get
module r_8_30_3_weak_get;
  class C; int v = 3; endclass
  C o; weak_reference #(C) w;
  initial begin o = new; w = new(o); `CHK("8.30.3-weak-get", w.get() == o && w.get().v == 3) end
endmodule
//@rule 8.30.4-weak-clear
module r_8_30_4_weak_clear;
  class C; endclass
  C o; weak_reference #(C) w;
  initial begin o = new; w = new(o); w.clear(); `CHK("8.30.4-weak-clear", w.get() == null && o != null) end
endmodule
//@rule 8.30.5-weak-get-id
module r_8_30_5_weak_get_id;
  class C; endclass
  C o; longint id1, id2;
  initial begin o = new; id1 = weak_reference#(C)::get_id(o); id2 = weak_reference#(C)::get_id(o); `CHK("8.30.5-weak-get-id", id1 == id2 && id1 != 0 && weak_reference#(C)::get_id(null) == 0) end
endmodule
