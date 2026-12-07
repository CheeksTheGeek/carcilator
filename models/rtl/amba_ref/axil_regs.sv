// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// axil_regs: an AXI4-Lite register block (IHI0022 H.c chapter B1). N_REGS registers of DATA_W bits at BASE; byte write strobes are
// honoured (B1.1.3); registers 0..RO_REGS-1 are read only (a write answers SLVERR and changes nothing); addresses outside the block
// answer DECERR (reads return zero). Write address and write data are accepted independently (either may come first, no
// dependency between the channels, A3.3), the response follows both. One transaction at a time per direction; responses are in
// order. All outputs are registered. There are no IDs (B1.1.4), no EXOKAY, every access is full bus width.

module axil_regs #(
  parameter int DATA_W  = 32,
  parameter int ADDR_W  = 32,
  parameter int N_REGS  = 16,
  parameter int RO_REGS = 0,
  parameter logic [63:0] BASE = 64'h0
) (
  input  logic                aclk,
  input  logic                aresetn,
  input  logic [ADDR_W-1:0]   awaddr,
  input  logic [2:0]          awprot,
  input  logic                awvalid,
  output logic                awready,
  input  logic [DATA_W-1:0]   wdata,
  input  logic [DATA_W/8-1:0] wstrb,
  input  logic                wvalid,
  output logic                wready,
  output logic [1:0]          bresp,
  output logic                bvalid,
  input  logic                bready,
  input  logic [ADDR_W-1:0]   araddr,
  input  logic [2:0]          arprot,
  input  logic                arvalid,
  output logic                arready,
  output logic [DATA_W-1:0]   rdata,
  output logic [1:0]          rresp,
  output logic                rvalid,
  input  logic                rready
);
  localparam int NB = DATA_W / 8;

  logic [DATA_W-1:0] regs [0:N_REGS-1];
  initial for (int k = 0; k < N_REGS; k++) regs[k] = '0;

  // index of the register an address selects; valid only inside the block
  function automatic logic [31:0] reg_index(input logic [ADDR_W-1:0] a);
    return 32'((64'(a) - BASE) / NB);
  endfunction
  function automatic logic in_block(input logic [ADDR_W-1:0] a);
    return (64'(a) >= BASE) && (reg_index(a) < N_REGS);
  endfunction

  // ---- write
  logic              opened_w, aw_h, w_h;
  logic [ADDR_W-1:0] aw_addr;
  logic [DATA_W-1:0] w_data;
  logic [NB-1:0]     w_strb;

  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      opened_w <= 1'b0; aw_h <= 1'b0; w_h <= 1'b0; awready <= 1'b0; wready <= 1'b0; bvalid <= 1'b0; bresp <= 2'b00;
    end else begin
      if (!opened_w) begin
        opened_w <= 1'b1; awready <= 1'b1; wready <= 1'b1;
      end
      if (awvalid && awready) begin aw_h <= 1'b1; aw_addr <= awaddr; awready <= 1'b0; end
      if (wvalid && wready)   begin w_h <= 1'b1; w_data <= wdata; w_strb <= wstrb; wready <= 1'b0; end
      if (aw_h && w_h && !bvalid) begin
        aw_h <= 1'b0; w_h <= 1'b0; bvalid <= 1'b1;
        if (!in_block(aw_addr)) bresp <= 2'b11;                          // DECERR
        else if (reg_index(aw_addr) < RO_REGS) bresp <= 2'b10;           // SLVERR
        else begin
          bresp <= 2'b00;
          for (int l = 0; l < NB; l++)
            if (w_strb[l]) regs[reg_index(aw_addr)][8*l +: 8] <= w_data[8*l +: 8];
        end
      end
      if (bvalid && bready) begin bvalid <= 1'b0; awready <= 1'b1; wready <= 1'b1; end
    end
  end

  // ---- read
  logic opened_r;
  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      opened_r <= 1'b0; arready <= 1'b0; rvalid <= 1'b0; rdata <= '0; rresp <= 2'b00;
    end else begin
      if (!opened_r) begin opened_r <= 1'b1; arready <= 1'b1; end
      if (arvalid && arready) begin
        arready <= 1'b0; rvalid <= 1'b1;
        if (in_block(araddr)) begin rdata <= regs[reg_index(araddr)]; rresp <= 2'b00; end
        else begin rdata <= '0; rresp <= 2'b11; end
      end
      if (rvalid && rready) begin rvalid <= 1'b0; arready <= 1'b1; end
    end
  end
endmodule
