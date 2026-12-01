// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Stand-in for the Platform Designer system `reset_release` of verilog-pcie's DE10_Agilex example (an Intel Reset Release IP,
// altera_s10_user_rst_clkgate, exporting ninit_done): ninit_done is high until the device is "configured", then low.
// Written from that behaviour (the IP's only output), no vendor model.
`timescale 1ps/1ps
module reset_release (
    output wire ninit_done
);
    reg r = 1'b1;
    initial #50000 r = 1'b0;
    assign ninit_done = r;
endmodule
