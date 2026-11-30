// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCEMI-F-FUNC-ONLY (HDL side): SV-Connect pairs are functions only, this one is a task.
`timescale 1ps/1ps
module bad_func_only;
  export "DPI-C" task f4;
  task f4(input int unsigned a);
  endtask
endmodule
