// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCEMI-F-PAIR-RET (HDL side): the HVL side returns int, this one bit.
`timescale 1ps/1ps
module bad_pair_ret;
  export "DPI-C" function f2;
  function bit f2(input int unsigned a);
    return 1'b1;
  endfunction
endmodule
