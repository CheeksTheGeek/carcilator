// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCEMI-F-TYPE: a real argument and result are outside Table 5.3.
`timescale 1ps/1ps
module bad_type;
  import "DPI-C" function real scale(input real x);
endmodule
