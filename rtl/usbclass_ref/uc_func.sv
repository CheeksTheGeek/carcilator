// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The class function behind the front end: FUNC 1 uc_msc, 2 uc_hid, 3 uc_ncm, 4 uc_uvc (isochronous), 5 uc_uac, 6 uc_uvc (bulk),
// 7 uc_uvc (isochronous, high bandwidth), 8 uc_uac (high bandwidth).
`timescale 1ps/1ps

module uc_func #(
  parameter FUNC = 1
) (
`include "uc_ports.svh"
);
  generate
    if (FUNC == 1) begin : g_msc
      uc_msc f (
`include "uc_conn.svh"
      );
    end else if (FUNC == 2) begin : g_hid
      uc_hid f (
`include "uc_conn.svh"
      );
    end else if (FUNC == 3) begin : g_ncm
      uc_ncm f (
`include "uc_conn.svh"
      );
    end else if (FUNC == 4) begin : g_uvc
      uc_uvc #(.BULK(0)) f (
`include "uc_conn.svh"
      );
    end else if (FUNC == 5) begin : g_uac
      uc_uac f (
`include "uc_conn.svh"
      );
    end else if (FUNC == 6) begin : g_uvcb
      uc_uvc #(.BULK(1)) f (
`include "uc_conn.svh"
      );
    end else if (FUNC == 7) begin : g_uvchb
      uc_uvc #(.BULK(2)) f (
`include "uc_conn.svh"
      );
    end else begin : g_uachb
      uc_uac #(.HB(1)) f (
`include "uc_conn.svh"
      );
    end
  endgenerate
endmodule
