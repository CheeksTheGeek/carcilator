`include "chk.svh"
//@rule 3.12.1-compilation-unit
int lrmA_unit_var = 5;
function automatic int lrmA_unit_fn(int x); return x + lrmA_unit_var; endfunction
module r_3_12_1_compilation_unit;
  initial `CHK("3.12.1-compilation-unit", lrmA_unit_var == 5 && $unit::lrmA_unit_var == 5 && lrmA_unit_fn(1) == 6)
endmodule
//@rule 3.14.2.2-timeunit-keywords
module r_3_14_2_2_timeunit_keywords;
  timeunit 1ns; timeprecision 1ps;
  realtime t;
  initial begin #1.5; t = $realtime; `CHK("3.14.2.2-timeunit-keywords", t == 1.5) end
endmodule
//@rule 3.14.2.1-timescale-directive
`timescale 1ns/100ps
module r_3_14_2_1_timescale_directive;
  realtime t;
  initial begin #1.26; t = $realtime; `CHK("3.14.2.1-timescale-directive", t == 1.3) end
endmodule
//@rule 3.14.2.3-timeunit-overrides-timescale
`timescale 1ns/1ns
module r_3_14_2_3_timeunit_overrides_timescale;
  timeunit 10ns; timeprecision 1ns;
  realtime t;
  initial begin #2; t = $realtime; `CHK("3.14.2.3-timeunit-overrides-timescale", t == 2.0) end
endmodule
//@rule 3.14.2.2-timeunit-query
module r_3_14_2_2_timeunit_query;
  timeunit 1ns; timeprecision 1ps;
  initial `CHK("3.14.2.2-timeunit-query", $timeunit == -9 && $timeprecision == -12)
endmodule
