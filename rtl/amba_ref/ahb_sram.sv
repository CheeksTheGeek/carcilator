// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// ahb_sram: an AHB-Lite SRAM Subordinate (IHI0033 Issue C), little-endian, with write strobes (C 3.5).
//   * The address phase is sampled only when HREADY is HIGH and HSEL is HIGH and HTRANS is NONSEQ or SEQ (C 4.2); IDLE and BUSY get a
//     zero-wait OKAY (C 3.2).
//   * The write lands at the edge that ends its data phase (HREADY HIGH), using HWDATA / HWSTRB of that cycle; reads are combinational
//     from the array in the data phase, so a read right after a write of the same address (whose address phase overlaps the write's data
//     phase) sees the new data: the write is committed before the read's data phase starts. No forwarding is needed (and none is wanted:
//     registering the read data at the address phase would need it).
//   * 0..WAIT_MAX wait states per transfer (LFSR). Accesses outside the 2**MEM_AW byte array, and [ERR_LO, ERR_HI) answer the two-cycle
//     ERROR response (C 5.1.3) after the wait states; HRDATA is 0 during an ERROR.
//   * HREADYOUT / HRESP are registers; HRDATA is combinational from registered state only.
//   * BUG = 1: the ERROR response is a single cycle (HRESP and HREADYOUT HIGH together): checker rule RS-1.
//     BUG = 2: a sub-word write updates the whole word (the lanes outside the transfer are written too): scoreboard.
module ahb_sram #(
  parameter int DATA_W   = 32,
  parameter int ADDR_W   = 32,
  parameter int MEM_AW   = 16,
  parameter int WAIT_MAX = 0,
  parameter int ERR_LO   = 0,
  parameter int ERR_HI   = 0,
  parameter int BUG      = 0
) (
  input  logic                hclk,
  input  logic                hresetn,
  input  logic                hsel,
  input  logic [ADDR_W-1:0]   haddr,
  input  logic [1:0]          htrans,
  input  logic                hwrite,
  input  logic [2:0]          hsize,
  input  logic [DATA_W-1:0]   hwdata,
  input  logic [DATA_W/8-1:0] hwstrb,
  input  logic                hready,
  output logic                hreadyout,
  output logic                hresp,
  output logic [DATA_W-1:0]   hrdata
);
  localparam int NB  = DATA_W / 8;
  localparam int LSB = $clog2(NB);
  logic [7:0] mem [0:(1 << MEM_AW) - 1];
  initial for (int k = 0; k < (1 << MEM_AW); k++) mem[k] = 8'h00;

  // data phase state
  logic              dp_valid, dp_write, dp_err;
  logic [ADDR_W-1:0] dp_addr;
  logic [2:0]        dp_size;
  logic [1:0]        ph;       // 0 OK, 1 waiting, 2 ERROR first cycle, 3 ERROR second cycle
  logic [3:0]        wcnt;
  logic [15:0]       lfsr;
  logic              hreadyout_q;
  // HREADYOUT is HIGH while HRESETn is LOW (C 7.1.2): the register may still be unknown at the first reset edge
  assign hreadyout = ~hresetn | hreadyout_q;

  wire [MEM_AW-1:0] a_lo = MEM_AW'(dp_addr);
  wire [MEM_AW-1:0] a_base = a_lo & ~MEM_AW'(NB - 1);

  logic [DATA_W-1:0] rword;
  always_comb for (int l = 0; l < NB; l++) rword[8*l +: 8] = mem[a_base + MEM_AW'(l)];

  // lane mask of the data-phase transfer
  // (the offset is assigned, not initialised in its declaration: a declaration initialiser of a static variable runs once)
  logic [NB-1:0] lanes;
  int            off;
  always_comb begin
    lanes = '0;
    off   = int'(dp_addr[LSB-1:0]) & ~((1 << dp_size) - 1);
    for (int l = 0; l < NB; l++) begin
      if (l >= off && l < off + (1 << dp_size)) lanes[l] = 1'b1;
    end
    if (BUG == 2) lanes = '1;
  end

  assign hrdata = (dp_valid && !dp_write && !dp_err && ph == 2'd0) ? rword : '0;

  wire in_err_win = (int'(haddr) >= ERR_LO) && (int'(haddr) < ERR_HI);
  wire out_of_mem = (haddr >= ADDR_W'(1 << MEM_AW));

  always_ff @(posedge hclk) begin
    if (!hresetn) begin
      dp_valid  <= 1'b0;
      dp_write  <= 1'b0;
      dp_err    <= 1'b0;
      dp_addr   <= '0;
      dp_size   <= '0;
      ph        <= 2'd0;
      wcnt      <= '0;
      lfsr      <= 16'hBEEF;
      hreadyout_q <= 1'b1;
      hresp     <= 1'b0;
    end else begin
      lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
      if (hready) begin
        // the data phase that was in progress completes: commit a write
        if (dp_valid && dp_write && !dp_err) begin
          for (int l = 0; l < NB; l++)
            if (lanes[l] && (hwstrb[l] || BUG == 2)) mem[a_base + MEM_AW'(l)] <= hwdata[8*l +: 8];
        end
        // the address phase on the bus
        dp_valid <= hsel && htrans[1];
        dp_write <= hwrite;
        dp_addr  <= haddr;
        dp_size  <= hsize;
        dp_err   <= out_of_mem || in_err_win;
        ph        <= 2'd0;
        hreadyout_q <= 1'b1;
        hresp     <= 1'b0;
        if (hsel && htrans[1]) begin
          if (WAIT_MAX != 0 && (4'(lfsr[3:0] % (WAIT_MAX + 1)) != 4'd0)) begin
            ph        <= 2'd1;
            wcnt      <= 4'(lfsr[3:0] % (WAIT_MAX + 1));
            hreadyout_q <= 1'b0;
          end else if (out_of_mem || in_err_win) begin
            if (BUG == 1) begin
              ph <= 2'd3;
              hresp <= 1'b1;
            end else begin
              ph <= 2'd2;
              hreadyout_q <= 1'b0;
              hresp <= 1'b1;
            end
          end
        end
      end else begin
        case (ph)
          2'd1: begin
            wcnt <= wcnt - 4'd1;
            if (wcnt == 4'd1) begin
              if (dp_err) begin
                ph <= (BUG == 1) ? 2'd3 : 2'd2;
                hresp <= 1'b1;
                hreadyout_q <= (BUG == 1);
              end else begin
                ph <= 2'd0;
                hreadyout_q <= 1'b1;
              end
            end
          end
          2'd2: begin
            ph        <= 2'd3;
            hreadyout_q <= 1'b1;
          end
          default: ;
        endcase
      end
    end
  end
endmodule
