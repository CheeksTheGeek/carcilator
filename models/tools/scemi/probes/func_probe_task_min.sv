// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Minimal repro of finding S1: an export task that waits makes the native generator fall back to the hybrid one, and the Rust DPI
// module is then not installed: the call of c_hello aborts although it has nothing to do with the task.
module tb;
  import "DPI-C" function void c_hello();
  export "DPI-C" task e_wait;
  task e_wait(input int n);
    #(n);
  endtask
  initial c_hello();
endmodule
