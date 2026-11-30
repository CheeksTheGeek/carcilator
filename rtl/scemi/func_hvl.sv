// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The HVL side of the SV-Connect pairing of the function-based example (SCE-MI 2.4 5.6.3): what a SystemVerilog testbench declares
// to call func_xactor.sv's exports and to receive its imports. Not simulated here (the host of the example is Rust); it is the
// declaration side that `scemi-lint --pair` checks against func_xactor.sv (tools/scemi/lint_all.sh).
package scemi_func_hvl;
  import "DPI-C" context function void svcSetScope_scemi_func_hvl();
  // inbound (HVL to HDL)
  import "DPI-C" context function bit svc_xa_put(input chandle scope, input int unsigned word, input bit last);
  import "DPI-C" context function void svc_xa_credit(input chandle scope, input int unsigned n);
  // outbound (HDL to HVL)
  export "DPI-C" function svc_xa_result;
  export "DPI-C" function svc_xa_note;
  function void svc_xa_result(input chandle scope, input int unsigned crc, input int unsigned len, input int unsigned sum);
  endfunction
  function void svc_xa_note(input chandle scope, input int unsigned x);
  endfunction
endpackage
