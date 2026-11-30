// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCEMI-F-STR-DIR: a string argument on an export (5.6.1.3.2: strings are allowed on imports only).
`timescale 1ps/1ps
module bad_str_export;
  export "DPI-C" function name_it;
  function void name_it(input string s);
  endfunction
endmodule
