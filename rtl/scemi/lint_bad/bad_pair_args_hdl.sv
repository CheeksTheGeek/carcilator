// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCEMI-F-PAIR-ARGS (HDL side): the HVL side lacks the leading chandle.
`timescale 1ps/1ps
module bad_pair_args;
  export "DPI-C" function f3;
  function bit f3(input int unsigned a, input bit b);
    return 1'b1;
  endfunction
endmodule
