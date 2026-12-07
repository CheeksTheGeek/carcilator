// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// AXI Bridge for PCI Express Gen3 (PG194 v3.0): an independent SystemVerilog monitor of the pin-level rules (docs/ref/axipcie3/rules.md), written from the
// guide, not from crates/axipcie3/src/chk.rs. It reports `A3MON-VIOLATION <rule> t=<time>` for every breach and prints `A3MON: armed` at the first clock;
// the E2E gate (tools/axipcie3/run_all.sh) requires the armed line and no violation line. Rules: A3-CLK-1, A3-RST-1, A3-RST-2, A3-MST-1..4, A3-SLV-1,
// A3-TRN-6, A3-INT-1, A3-INTX-1, A3-MSI-1, A3-MSI-2, A3-MSI-4.
// a3_misuse (same file): the user-side faults of +MISUSE=<n>: 1 holds the MSI request two cycles (A3-MSI-1), 2 asks for a vector beyond the enabled ones
// (A3-MSI-2), 3 reasserts the legacy request before the second grant (A3-INTX-1).

module a3_mon #(parameter DW = 128, parameter AXW = 32, parameter [63:0] AP0_LO = 64'h4000_0000, parameter [63:0] AP0_HI = 64'h4000_ffff,
                parameter [63:0] AP1_LO = 64'h5000_0000, parameter [63:0] AP1_HI = 64'h5000_0fff, parameter longint PERIOD_PS = 4000) (
  input wire clk, input wire sys_rst_n, input wire axi_aresetn, input wire axi_ctl_aresetn,
  input wire interrupt_out, input wire intx_msi_request, input wire intx_msi_grant, input wire msi_enable, input wire [4:0] msi_vector_num, input wire [2:0] msi_vector_width,
  input wire [AXW-1:0] m_awaddr, input wire [7:0] m_awlen, input wire [2:0] m_awsize, input wire [1:0] m_awburst, input wire m_awvalid, input wire m_awready,
  input wire [DW-1:0] m_wdata, input wire [DW/8-1:0] m_wstrb, input wire m_wlast, input wire m_wvalid, input wire m_wready,
  input wire [1:0] m_bresp, input wire m_bvalid, input wire m_bready,
  input wire [AXW-1:0] m_araddr, input wire [7:0] m_arlen, input wire [2:0] m_arsize, input wire [1:0] m_arburst, input wire m_arvalid, input wire m_arready,
  input wire [DW-1:0] m_rdata, input wire [1:0] m_rresp, input wire m_rlast, input wire m_rvalid, input wire m_rready,
  input wire [AXW-1:0] s_awaddr, input wire [7:0] s_awlen, input wire [2:0] s_awsize, input wire [1:0] s_awburst, input wire s_awvalid, input wire s_awready,
  input wire [DW-1:0] s_wdata, input wire [DW/8-1:0] s_wstrb, input wire s_wlast, input wire s_wvalid, input wire s_wready,
  input wire [1:0] s_bresp, input wire s_bvalid, input wire s_bready,
  input wire [AXW-1:0] s_araddr, input wire [7:0] s_arlen, input wire [2:0] s_arsize, input wire [1:0] s_arburst, input wire s_arvalid, input wire s_arready,
  input wire [DW-1:0] s_rdata, input wire [1:0] s_rresp, input wire s_rlast, input wire s_rvalid, input wire s_rready
);
  localparam LANES = DW / 8;
  localparam [2:0] FULL = $clog2(LANES);
  integer nviol = 0;
  integer edges = 0;
  longint last_t = 0;
  initial $display("A3MON: armed");

  task viol(input [8*10-1:0] rule);
    begin nviol = nviol + 1; $display("A3MON-VIOLATION %0s t=%0t", rule, $time); end
  endtask

  function in_aperture(input [AXW-1:0] a);
    in_aperture = (a >= AP0_LO && a <= AP0_HI) || (a >= AP1_LO && a <= AP1_HI);
  endfunction

  // ---- A3-CLK-1: every period of axi_aclk is exactly the configured one
  always @(posedge clk) begin
    if (last_t != 0 && ($time - last_t) != PERIOD_PS) viol("A3-CLK-1");
    last_t = $time;
    edges = edges + 1;
  end

  // ---- A3-RST-1 / A3-RST-2
  integer rst_n = -1;
  reg ctl_q = 1'b0;
  always @(posedge clk) begin
    ctl_q <= axi_ctl_aresetn;
    if (sys_rst_n) begin
      rst_n = (rst_n < 0) ? 0 : rst_n + 1;
      if (axi_ctl_aresetn && !ctl_q && rst_n < 3) viol("A3-RST-1");
      if (!axi_ctl_aresetn && rst_n == 3) viol("A3-RST-1");
    end else begin
      rst_n = -1;
      if (axi_ctl_aresetn) viol("A3-RST-1");
    end
    if (axi_aresetn && (!sys_rst_n || !axi_ctl_aresetn)) viol("A3-RST-2");
  end

  // ---- master port: INCR (A3-MST-1), full-width bursts or a 1 DW single beat (A3-MST-2), 4 KB (A3-MST-3), contiguous strobes (A3-MST-4)
  integer mbeat = 0;
  reg [63:0] bytes_c, endc;
  task mchk(input [AXW-1:0] addr, input [7:0] len, input [2:0] size, input [1:0] burst);
    begin
      if (burst != 2'd1) viol("A3-MST-1");
      if (!(size == FULL || (len == 0 && size == 3'd2))) viol("A3-MST-2");
      bytes_c = 64'd1 << size;
      endc = (({32'd0, addr} & ~(bytes_c - 1)) + (len + 1) * bytes_c);
      if (({32'd0, addr} >> 12) != ((endc - 1) >> 12)) viol("A3-MST-3");
    end
  endtask
  reg [LANES-1:0] sb;
  integer tz, ones, k;
  always @(posedge clk) if (axi_aresetn) begin
    if (m_awvalid && m_awready) mchk(m_awaddr, m_awlen, m_awsize, m_awburst);
    if (m_arvalid && m_arready) mchk(m_araddr, m_arlen, m_arsize, m_arburst);
    if (m_wvalid && m_wready) begin
      sb = m_wstrb;
      tz = 0; while (tz < LANES && !sb[tz]) tz = tz + 1;
      ones = 0; for (k = 0; k < LANES; k = k + 1) ones = ones + sb[k];
      // the valid bytes are one run: first beat ends at the top lane (unless it is also the last), last beat starts at lane 0, middle beats are full
      if (ones == 0) viol("A3-MST-4");
      else if (mbeat == 0 && m_wlast) begin if (!(((sb >> tz) & ((sb >> tz) + 1)) == 0)) viol("A3-MST-4"); end
      else if (mbeat == 0) begin if (!(sb[LANES-1] && ((sb >> tz) & ((sb >> tz) + 1)) == 0)) viol("A3-MST-4"); end
      else if (m_wlast) begin if (!(sb[0] && ((sb & (sb + 1)) == 0))) viol("A3-MST-4"); end
      else if (sb != {LANES{1'b1}}) viol("A3-MST-4");
      mbeat = m_wlast ? 0 : mbeat + 1;
    end
  end

  // ---- slave port: a non-INCR burst or an address outside every AXI BAR is answered SLVERR (A3-SLV-1, A3-TRN-6)
  reg [1:0] bq [0:15]; integer bh = 0, bt = 0;   // expected B: 0 = anything, 1 = SLVERR/SIB, 2 = SLVERR/miss
  reg [1:0] rq [0:15]; reg [8:0] rn [0:15]; integer rh = 0, rt = 0, rbeat = 0;
  always @(posedge clk) if (axi_aresetn) begin
    if (s_awvalid && s_awready) begin bq[bt % 16] <= (s_awburst != 2'd1) ? 2'd1 : !in_aperture(s_awaddr) ? 2'd2 : 2'd0; bt = bt + 1; end
    if (s_arvalid && s_arready) begin rq[rt % 16] <= (s_arburst != 2'd1) ? 2'd1 : !in_aperture(s_araddr) ? 2'd2 : 2'd0; rn[rt % 16] <= s_arlen + 1; rt = rt + 1; end
    if (s_bvalid && s_bready) begin
      if (bq[bh % 16] != 2'd0 && s_bresp != 2'd2) viol(bq[bh % 16] == 2'd1 ? "A3-SLV-1" : "A3-TRN-6");
      bh = bh + 1;
    end
    if (s_rvalid && s_rready) begin
      if (rq[rh % 16] != 2'd0 && s_rresp != 2'd2) viol(rq[rh % 16] == 2'd1 ? "A3-SLV-1" : "A3-TRN-6");
      rbeat = rbeat + 1;
      if (s_rlast) begin rh = rh + 1; rbeat = 0; end
    end
  end

  // ---- interrupts: A3-MSI-1 (one-cycle request), A3-MSI-2 (vector < 2^width), A3-MSI-4 (a grant per request), A3-INTX-1 (second grant before reassert)
  reg req_q = 1'b0; integer msi_out = 0; reg owed_a = 1'b0, owed_d = 1'b0;
  wire rise = intx_msi_request && !req_q, fall = !intx_msi_request && req_q;
  always @(posedge clk) if (axi_aresetn) begin
    req_q <= intx_msi_request;
    if (msi_enable) begin
      if (intx_msi_request && req_q) viol("A3-MSI-1");
      if (rise) begin msi_out = msi_out + 1; if (msi_vector_num >= (6'd1 << msi_vector_width)) viol("A3-MSI-2"); end
      if (intx_msi_grant) begin if (msi_out == 0) viol("A3-MSI-4"); else msi_out = msi_out - 1; end
    end else begin
      if (rise && owed_d) viol("A3-INTX-1");
      if (rise) owed_a = 1'b1;
      if (fall && !owed_a) owed_d = 1'b1;
      if (intx_msi_grant) begin
        if (owed_a) begin owed_a = 1'b0; if (fall || !intx_msi_request) owed_d = 1'b1; end
        else owed_d = 1'b0;
      end
    end
  end
endmodule

module a3_misuse (input wire clk, input wire rstn, input wire irq, input wire msi_enable, input wire [2:0] width, output wire hold, output wire [4:0] vec);
  integer which;
  initial if (!$value$plusargs("MISUSE=%d", which)) which = 0;
  reg irq_d = 1'b0, rise_d = 1'b0, fall_d = 1'b0;
  always @(posedge clk) begin irq_d <= irq; rise_d <= irq & ~irq_d; fall_d <= ~irq & irq_d; end
  assign hold = (which == 1 && msi_enable) ? rise_d : (which == 3 && !msi_enable) ? fall_d : 1'b0;
  assign vec = (which == 2) ? (5'd1 << width) : 5'd0;
endmodule
