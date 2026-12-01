// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-in for the Xilinx Parameterized Macro xpm_memory_sdpram (simple dual-port RAM: write port A, read port B), written
// from the port / parameter / behaviour description of the public "UltraScale Architecture Libraries Guide" (UG974, section
// "XPM_MEMORY_SDPRAM"). No vendor simulation model was read or copied.
//
// Function: port A writes `dina` to `addra` on `clka` when `ena` and a bit of `wea` is set (one `wea` bit per BYTE_WRITE_WIDTH_A bits of
// `dina`); port B reads `addrb` on `clkb` when `enb` into the memory-output register; with READ_LATENCY_B = 1 that register is the
// output, with 2 or more the following register stages are enabled by `regceb`; `rstb` (synchronous, RST_MODE_B "SYNC") loads
// READ_RESET_VALUE_B ("0": zero) into the output register. WRITE_MODE_B "no_change": a read of the word being written in the same cycle
// returns the old content (the read data does not change on a write, UG974 describes the three modes for a single clock the same way
// for a simple dual port RAM: the read sees the previous value). The memory starts as zeros (USE_MEM_INIT 1, MEMORY_INIT_FILE "none").
// Not modelled: ECC, sleep, MEMORY_PRIMITIVE mapping, asynchronous (RST_MODE "ASYNC") reset, different widths on A and B.
`timescale 1ns/1ps

module xpm_memory_sdpram #(
  parameter int    ADDR_WIDTH_A            = 6,
  parameter int    ADDR_WIDTH_B            = 6,
  parameter int    AUTO_SLEEP_TIME         = 0,
  parameter int    BYTE_WRITE_WIDTH_A      = 32,
  parameter int    CASCADE_HEIGHT          = 0,
  parameter string CLOCKING_MODE           = "common_clock",
  parameter string ECC_MODE                = "no_ecc",
  parameter string MEMORY_INIT_FILE        = "none",
  parameter string MEMORY_INIT_PARAM       = "0",
  parameter string MEMORY_OPTIMIZATION     = "true",
  parameter string MEMORY_PRIMITIVE        = "auto",
  parameter int    MEMORY_SIZE             = 2048,
  parameter int    MESSAGE_CONTROL         = 0,
  parameter int    READ_DATA_WIDTH_B       = 32,
  parameter int    READ_LATENCY_B          = 2,
  parameter string READ_RESET_VALUE_B      = "0",
  parameter string RST_MODE_A              = "SYNC",
  parameter string RST_MODE_B              = "SYNC",
  parameter int    SIM_ASSERT_CHK          = 0,
  parameter int    USE_EMBEDDED_CONSTRAINT = 0,
  parameter int    USE_MEM_INIT            = 1,
  parameter int    USE_MEM_INIT_MMI        = 0,
  parameter string WAKEUP_TIME             = "disable_sleep",
  parameter int    WRITE_DATA_WIDTH_A      = 32,
  parameter string WRITE_MODE_B            = "no_change",
  parameter int    WRITE_PROTECT           = 1
) (
  output wire                          dbiterrb,
  output wire [READ_DATA_WIDTH_B-1:0]  doutb,
  output wire                          sbiterrb,
  input  wire [ADDR_WIDTH_A-1:0]       addra,
  input  wire [ADDR_WIDTH_B-1:0]       addrb,
  input  wire                          clka,
  input  wire                          clkb,
  input  wire [WRITE_DATA_WIDTH_A-1:0] dina,
  input  wire                          ena,
  input  wire                          enb,
  input  wire                          injectdbiterra,
  input  wire                          injectsbiterra,
  input  wire                          regceb,
  input  wire                          rstb,
  input  wire                          sleep,
  input  wire [WRITE_DATA_WIDTH_A/BYTE_WRITE_WIDTH_A-1:0] wea
);
  localparam int DEPTH = MEMORY_SIZE / WRITE_DATA_WIDTH_A;
  localparam int NB    = WRITE_DATA_WIDTH_A / BYTE_WRITE_WIDTH_A;
  localparam int L     = (READ_LATENCY_B < 1) ? 1 : READ_LATENCY_B;
  initial begin
    if (READ_DATA_WIDTH_B != WRITE_DATA_WIDTH_A) $fatal(1, "[%m] xpm_memory_sdpram stand-in: different widths on A and B are not modelled");
  end
  reg [WRITE_DATA_WIDTH_A-1:0] mem [0:DEPTH-1];
  reg [READ_DATA_WIDTH_B-1:0]  stage [0:L-1];
  integer i, b;
  initial begin
    for (i = 0; i < DEPTH; i = i + 1) mem[i] = '0;
    for (i = 0; i < L; i = i + 1) stage[i] = '0;
  end
  always @(posedge clka) begin
    if (ena) begin
      for (b = 0; b < NB; b = b + 1)
        if (wea[b]) mem[addra][b*BYTE_WRITE_WIDTH_A +: BYTE_WRITE_WIDTH_A] <= dina[b*BYTE_WRITE_WIDTH_A +: BYTE_WRITE_WIDTH_A];
    end
  end
  generate if (CLOCKING_MODE == "independent_clock") begin : g_b
    always @(posedge clkb) begin : rd
      integer k;
      if (rstb) begin
        for (k = 0; k < L; k = k + 1) stage[k] <= '0;
      end else begin
        if (enb) stage[0] <= mem[addrb];
        for (k = 1; k < L; k = k + 1) if (regceb) stage[k] <= stage[k-1];
      end
    end
  end else begin : g_b
    always @(posedge clka) begin : rd
      integer k;
      if (rstb) begin
        for (k = 0; k < L; k = k + 1) stage[k] <= '0;
      end else begin
        if (enb) stage[0] <= mem[addrb];
        for (k = 1; k < L; k = k + 1) if (regceb) stage[k] <= stage[k-1];
      end
    end
  end endgenerate
  assign doutb    = stage[L-1];
  assign sbiterrb = 1'b0;
  assign dbiterrb = 1'b0;
endmodule
