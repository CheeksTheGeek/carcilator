// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCEMI-F-PAIR-NAME (HDL side): the HVL side is named svx_f1, not svc_f1.
`timescale 1ps/1ps
module bad_pair_name;
  export "DPI-C" function f1;
  function bit f1(input int unsigned a);
    return 1'b1;
  endfunction
endmodule
