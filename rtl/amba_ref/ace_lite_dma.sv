// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// ACE-Lite I/O manager: a small DMA engine that reads and writes coherent memory in cache-line units (AXI4 INCR, 4 x 128-bit beats, no
// snoop channels, no RACK / WACK). One transaction at a time:
//   * ReadOnce            (ARDOMAIN = Outer Shareable, ARSNOOP = 0000) of a random line; a line this DMA owns is compared byte by byte with the
//                         data it wrote last (its own scoreboard, in RTL), any other line is only read;
//   * WriteUnique         (AWSNOOP = 000) a random subset of the bytes of an owned line (sparse WSTRB);
//   * WriteLineUnique     (AWSNOOP = 001) a whole owned line.
// Owned lines: line = OWN_LO + OWN_OFF + k * OWN_STRIDE (k >= 0, line < N_LINES): several DMAs share the area without overlapping. The
// caching managers of the system never store to owned lines, so a read-back mismatch is a real coherence or data-path fault.
// Memory line l starts with the 64-bit words 0x10000000 + 8 l + w (the interconnect's initial memory pattern).
// done: all N_OPS operations finished; err: sticky, a read-back mismatch; checked: number of owned-line read-backs compared.
// XDATA = 1: byte 16 of every line written (beat 1, byte 0) is always strobed and its low nibble is unknown (4'bx): the read-back comparison is
// 4-state exact (!==), so a line only reads back clean when the unknown bits travelled through the interconnect (memory, caches, snoop data) unchanged.
// +DMA_FAULT=1: once, after 20 operations, ARVALID is driven as X in the first cycle of an address phase (the pin monitor reports rule X-1).
module ace_lite_dma #(
  parameter int N_LINES = 8,
  parameter int OWN_LO = 4,
  parameter int OWN_STRIDE = 1,
  parameter int OWN_OFF = 0,
  parameter int N_OPS = 2000,
  parameter int SEED = 1,
  parameter int ISSUE_PCT = 30,
  parameter int XDATA = 0,
  parameter logic [31:0] BASE = 32'h8000_0000
) (
  input  logic         aclk,
  input  logic         aresetn,
  output logic         arvalid,
  input  logic         arready,
  output logic [7:0]   arid,
  output logic [31:0]  araddr,
  output logic [7:0]   arlen,
  output logic [2:0]   arsize,
  output logic [1:0]   arburst,
  output logic [3:0]   arcache,
  output logic [1:0]   ardomain,
  output logic [3:0]   arsnoop,
  output logic [1:0]   arbar,
  input  logic         rvalid,
  output logic         rready,
  input  logic [7:0]   rid,
  input  logic [127:0] rdata,
  input  logic [3:0]   rresp,
  input  logic         rlast,
  output logic         awvalid,
  input  logic         awready,
  output logic [7:0]   awid,
  output logic [31:0]  awaddr,
  output logic [7:0]   awlen,
  output logic [2:0]   awsize,
  output logic [1:0]   awburst,
  output logic [3:0]   awcache,
  output logic [1:0]   awdomain,
  output logic [2:0]   awsnoop,
  output logic [1:0]   awbar,
  output logic         wvalid,
  input  logic         wready,
  output logic [127:0] wdata,
  output logic [15:0]  wstrb,
  output logic         wlast,
  input  logic         bvalid,
  output logic         bready,
  input  logic [7:0]   bid,
  input  logic [1:0]   bresp,
  output logic         done,
  output logic         err,
  output logic [31:0]  checked,
  output logic [31:0]  ops
);
  localparam int N_OWN = (N_LINES - OWN_LO - OWN_OFF + OWN_STRIDE - 1) / OWN_STRIDE;

  typedef enum logic [2:0] {S_IDLE, S_AR, S_R, S_AW, S_W, S_B} state_t;
  state_t state;

  logic [31:0] lfsr;
  logic [7:0]  exp_mem [0:N_LINES*64-1];
  logic [127:0] wbuf [0:3];
  logic [15:0]  sbuf [0:3];
  logic [1:0]  beat;
  logic [7:0]  cur_line;
  logic        cur_own;
  logic [7:0]  next_id;
  logic [31:0] n_ops_done;

  function automatic logic [31:0] step(input logic [31:0] x);
    logic [31:0] y;
    y = x ^ (x << 13);
    y = y ^ (y >> 17);
    y = y ^ (y << 5);
    return y;
  endfunction

  // random numbers of one op: successive LFSR steps (names r0 .. r11)
  logic [31:0] r [0:11];
  always_comb begin
    r[0] = step(lfsr);
    for (int i = 1; i < 12; i++) r[i] = step(r[i-1]);
  end

  initial begin
    for (int l = 0; l < N_LINES; l++)
      for (int w = 0; w < 8; w++)
        for (int b = 0; b < 8; b++)
          exp_mem[l*64 + w*8 + b] = ((32'h1000_0000 + l*8 + w) >> (8*b)) & 8'hff;
  end

  assign arlen = 8'd3;
  assign awlen = 8'd3;
  assign arsize = 3'd4;
  assign awsize = 3'd4;
  assign arburst = 2'b01;
  assign awburst = 2'b01;
  assign arcache = 4'b1111;
  assign awcache = 4'b1111;
  assign ardomain = 2'b10;
  assign awdomain = 2'b10;
  assign arbar = 2'b00;
  assign awbar = 2'b00;
  assign arsnoop = 4'b0000;   // ReadOnce
  assign arid = next_id;
  assign awid = next_id;
  assign araddr = BASE + {cur_line, 6'b0};
  assign awaddr = BASE + {cur_line, 6'b0};
  assign wdata = wbuf[beat];
  assign wstrb = sbuf[beat];
  assign wlast = (beat == 2'd3);
  int fault_arg;
  logic xf_done;
  initial begin
    fault_arg = 0;
    if ($value$plusargs("DMA_FAULT=%d", fault_arg)) ;
  end
  wire xnow = (fault_arg == 1) && !xf_done && (n_ops_done >= 20) && (state == S_AR);
  assign arvalid = (state == S_AR) ? (xnow ? 1'bx : 1'b1) : 1'b0;
  assign awvalid = (state == S_AW);
  assign wvalid = (state == S_W);
  assign rready = (state == S_R);
  assign bready = (state == S_B);
  assign done = (n_ops_done >= N_OPS) && (state == S_IDLE);
  assign ops = n_ops_done;

  logic [7:0]  pick_own;
  logic [7:0]  pick_any;
  logic [1:0]  kind;     // 0 read any, 1 read own, 2 WriteUnique, 3 WriteLineUnique
  logic [3:0]  awsn;
  logic [127:0] t_wd [0:3];
  logic [15:0]  t_sb [0:3];
  assign awsnoop = awsn[2:0];

  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      state <= S_IDLE;
      lfsr <= 32'h2545_f491 ^ SEED;
      beat <= 2'd0;
      cur_line <= 8'd0;
      cur_own <= 1'b0;
      next_id <= 8'd0;
      n_ops_done <= 32'd0;
      err <= 1'b0;
      checked <= 32'd0;
      awsn <= 4'd0;
      xf_done <= 1'b0;
    end else begin
      if (xnow) xf_done <= 1'b1;
      case (state)
        S_IDLE: begin
          if (n_ops_done < N_OPS && (r[0] % 100) < ISSUE_PCT) begin
            lfsr <= r[11];
            pick_own = 8'(OWN_LO + OWN_OFF + (r[1] % N_OWN) * OWN_STRIDE);
            pick_any = 8'(r[2] % N_LINES);
            if ((r[3] % 100) < 30) kind = 2'd0;
            else if ((r[3] % 100) < 55) kind = 2'd1;
            else if ((r[3] % 100) < 80) kind = 2'd2;
            else kind = 2'd3;
            next_id <= next_id + 8'd1;
            beat <= 2'd0;
            if (kind == 2'd0) begin
              cur_line <= pick_any;
              cur_own <= (pick_any >= OWN_LO) && (((pick_any - OWN_LO) % OWN_STRIDE) == OWN_OFF);
              state <= S_AR;
            end else if (kind == 2'd1) begin
              cur_line <= pick_own;
              cur_own <= 1'b1;
              state <= S_AR;
            end else begin
              cur_line <= pick_own;
              cur_own <= 1'b1;
              awsn <= (kind == 2'd3) ? 4'b0001 : 4'b0000;
              for (int bt = 0; bt < 4; bt++) begin
                t_wd[bt] = {r[4 + bt], r[4 + (bt + 1) % 4], r[8 + bt], r[8 + (bt + 1) % 4]};
                t_sb[bt] = (kind == 2'd3) ? 16'hffff : 16'((r[4 + bt] ^ (r[8 + bt] >> 7)) & (r[8 + (bt + 2) % 4] | r[4 + (bt + 1) % 4]));
              end
              if (XDATA != 0) begin
                t_sb[1] = t_sb[1] | 16'h0001;
                t_wd[1][7:0] = {t_wd[1][7:4], 4'bx};
              end
              // WriteUnique: at least one byte strobe in the first beat
              if (kind == 2'd2) t_sb[0] = t_sb[0] | 16'h0001;
              for (int bt = 0; bt < 4; bt++) begin
                wbuf[bt] <= t_wd[bt];
                sbuf[bt] <= t_sb[bt];
                // the expected content of the line after this write
                for (int by = 0; by < 16; by++)
                  if (t_sb[bt][by]) exp_mem[pick_own*64 + bt*16 + by] <= t_wd[bt][8*by +: 8];
              end
              state <= S_AW;
            end
          end else lfsr <= r[0];
        end
        S_AR: if (arready) state <= S_R;
        S_R: if (rvalid) begin
          for (int by = 0; by < 16; by++)
            if (cur_own && rdata[8*by +: 8] !== exp_mem[cur_line*64 + beat*16 + by]) begin
              if (!err) $display("ACE-DMA FAIL line %0d beat %0d byte %0d: got %h want %h", cur_line, beat, by, rdata[8*by +: 8], exp_mem[cur_line*64 + beat*16 + by]);
              err <= 1'b1;
            end
          if (rlast) begin
            if (cur_own) checked <= checked + 32'd1;
            n_ops_done <= n_ops_done + 32'd1;
            state <= S_IDLE;
          end else beat <= beat + 2'd1;
        end
        S_AW: if (awready) begin state <= S_W; beat <= 2'd0; end
        S_W: if (wready) begin
          if (beat == 2'd3) state <= S_B;
          else beat <= beat + 2'd1;
        end
        S_B: if (bvalid) begin
          n_ops_done <= n_ops_done + 32'd1;
          state <= S_IDLE;
        end
        default: state <= S_IDLE;
      endcase
    end
  end
endmodule
