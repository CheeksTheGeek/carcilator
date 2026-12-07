// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Probe: a chandle argument and result on a Rust DPI import (the SV-Connect pairing of 5.6.3.1.3 puts a chandle first on the C-side function).
module tb;
  import "DPI-C" context function chandle get_ctx(input int id);
  import "DPI-C" function int use_ctx(input chandle h, input int x);
  chandle h;
  initial begin
    h = get_ctx(3);
    $display("PROBE chandle use -> %0d", use_ctx(h, 4));
  end
endmodule
