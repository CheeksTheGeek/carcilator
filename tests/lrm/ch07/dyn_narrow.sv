`include "chk.svh"
//@rule 7.8.7-assoc-method-arg-narrow
module r_7_8_7_assoc_method_arg_narrow;
  int a [int]; byte k; int ok;
  initial begin a[300] = 0; ok = a.first(k); `CHK("7.8.7-assoc-method-arg-narrow", ok == -1) end
endmodule
