// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench CSR driver for the generated LiteDRAM core (option A of docs/ref/litedram-ddr4.md): the software half of the
// DDR4 bring-up, ported from LiteX's BIOS, `litex/soc/software/liblitedram/sdram.c` and `accessors.c` at litex commit
// cb7527b6a2e731e6e126d34756ba2c1d9fb86f0a (2026.8), with the generated sdram_phy.h of this core (init_sequence()).
// Included INSIDE mi tb; needs the Wishbone regs wb_adr/wb_dat_w/wb_dat_r/wb_we/wb_cyc/wb_stb/wb_ack and user_clk.
//
// The C function each task mirrors is named in its comment. Deliberate, documented deviations from the BIOS (all are
// parameters, the BIOS values are the defaults of the parameter the C code uses):
//   CDIV, CD_MIN  cdelay(n) of the BIOS busy-waits ~3-4 n CPU cycles; here it waits max(n/CDIV, CD_MIN) sys cycles (CD_MIN = 14 >
//          the PHY's 8-cycle read latency: with a smaller value a DFII read returns the PREVIOUS read's data, an easy-to-miss driver bug).
//   TS     tap stride. The BIOS scans SDRAM_PHY_DELAYS=512 taps one by one; at ~4 ms of simulated time per scan that is
//          out of reach under any simulator here, so every full scan visits every TS-th tap (`inc` is repeated TS times
//          between probes) and window lengths count probes. The BIOS's own fast paths already use step
//          SDRAM_PHY_DELAYS/64 = 8, so TS = 8 reproduces them exactly. Centre positions are reported in taps.
//   WL_CMD_SCAN 0: the clock/command delay scan of sdram_write_leveling() is skipped and CMD delay forced to 0 taps, which is
//          the BIOS's own `_sdram_write_leveling_cmd_scan = 0; _sdram_write_leveling_cmd_delay = SDRAM_PHY_CMD_DELAY` path.
//   INIT_*  power-up waits of init_sequence() (cdelay(50000), cdelay(10000)): the DRAM model must be built with matching
//          fast-init values; the JEDEC minima (200 us RESET_n low, 500 us before CKE) are the model's `FAST_*` parameters.
// Memtest (sdram_init()'s `memtest()`) is replaced by the scoreboarded traffic phase of the testbench.

localparam CSR_INIT_DONE = 32'h0000_0000, CSR_INIT_ERROR = 32'h0000_0004;
localparam CSR_PHY_RST = 32'h800, CSR_EN_VTC = 32'h804, CSR_HALF_TAPS = 32'h808, CSR_WLEVEL_EN = 32'h80c,
           CSR_WLEVEL_STROBE = 32'h810, CSR_CDLY_RST = 32'h814, CSR_CDLY_INC = 32'h818, CSR_CDLY_VALUE = 32'h81c,
           CSR_DLY_SEL = 32'h820, CSR_RDLY_DQ_RST = 32'h824, CSR_RDLY_DQ_INC = 32'h828, CSR_RDLY_BS_RST = 32'h82c,
           CSR_RDLY_BS = 32'h830, CSR_WDLY_DQ_RST = 32'h834, CSR_WDLY_DQ_INC = 32'h838, CSR_WDLY_DQS_RST = 32'h83c,
           CSR_WDLY_DQS_INC = 32'h840, CSR_WDLY_DQS_CNT = 32'h844, CSR_WDLY_BS_RST = 32'h848, CSR_WDLY_BS = 32'h84c,
           CSR_RDPHASE = 32'h850, CSR_WRPHASE = 32'h854, CSR_DFII_CONTROL = 32'h1000;
localparam DFII_CONTROL_SEL = 1, DFII_CONTROL_CKE = 2, DFII_CONTROL_ODT = 4, DFII_CONTROL_RESET_N = 8;
localparam DFII_COMMAND_CS = 1, DFII_COMMAND_WE = 2, DFII_COMMAND_CAS = 4, DFII_COMMAND_RAS = 8,
           DFII_COMMAND_WRDATA = 16, DFII_COMMAND_RDDATA = 32;
localparam PHASES = 4, MODULES = 2, DELAYS = 512, BITSLIPS = 8, SDRAM_PHY_RDPHASE = 1, SDRAM_PHY_WRPHASE = 3;
localparam DDRX_MR_WRLVL_ADDRESS = 1, DDRX_MR_WRLVL_RESET = 769, DDRX_MR_WRLVL_BIT = 7, SDRAM_DDR4_MR3 = 0;
localparam [31:0] LFSR32_TAPS = 32'h80200003;

// ---- tunables (see the header) ------------------------------------------------------------------------------------
integer CDIV = 10, CD_MIN = 14, TS = 16, WL_CMD_SCAN = 0, WB_IDLE = 2, WL_LOOPS_FAST = 16, WL_LOOPS_VALIDATE = 32, WL_VALIDATE_RANGE = 32;
integer INIT_WAIT_RESET = 4000, INIT_WAIT_CKE = 400;     // sys cycles (20 us / 2 us) for cdelay(50000)/cdelay(10000) of init_sequence(): the model's FAST_CKE_PS = 20 us
integer verbose = 1;

// action ids for sdram_leveling_action()
localparam A_READ_RST_DLY = 0, A_READ_INC_DLY = 1, A_READ_RST_BS = 2, A_READ_INC_BS = 3,
           A_WRITE_RST_DELAY = 4, A_WRITE_INC_DELAY = 5, A_WRITE_RST_BS = 6, A_WRITE_INC_BS = 7;

// ---- Wishbone CSR access (csr_write_simple / csr_read_simple) ----------------------------------------------------
task csr_wr(input [31:0] byteaddr, input [31:0] d);
  begin
    @(posedge user_clk); wb_adr <= byteaddr[31:2]; wb_dat_w <= d; wb_we <= 1; wb_cyc <= 1; wb_stb <= 1;
    @(posedge user_clk); while (!wb_ack) @(posedge user_clk);
    wb_cyc <= 0; wb_stb <= 0; wb_we <= 0;
    repeat (WB_IDLE) @(posedge user_clk);
  end
endtask
task csr_rd(input [31:0] byteaddr, output [31:0] d);
  begin
    @(posedge user_clk); wb_adr <= byteaddr[31:2]; wb_we <= 0; wb_cyc <= 1; wb_stb <= 1;
    @(posedge user_clk); while (!wb_ack) @(posedge user_clk);
    d = wb_dat_r; wb_cyc <= 0; wb_stb <= 0;
    repeat (WB_IDLE) @(posedge user_clk);
  end
endtask
task cdelay(input integer n);      // cdelay(): n CPU cycles -> n/CDIV sys cycles, never fewer than CD_MIN: the PHY needs read_latency =
  integer k;                       // cl_sys_latency+5 = 8 sys cycles (+ the CSR/ISERDES pipeline) before a DFII read returns data (a BIOS
  begin                            // loop iteration is ~3-4 CPU cycles, so cdelay(15) is ~50 cycles there)
    k = n / CDIV; if (k < CD_MIN) k = CD_MIN;
    repeat (k) @(posedge user_clk);
  end
endtask
function integer popcount(input [31:0] x);       // x/z bits (no data driven, e.g. a window outside the burst) count as errors
  integer i;
  begin popcount = 0; for (i = 0; i < 32; i = i + 1) if (x[i] !== 1'b0) popcount = popcount + 1; end
endfunction

// ---- DFII helpers (sdram_dfii_pix_*, command_px, sdram_dfii_pird_*/piwr_*) --------------------------------------------
function [31:0] pi_base(input integer p); pi_base = 32'h1004 + 32'h18 * p; endfunction   // command; +4 issue, +8 addr, +c baddr, +10 wrdata, +14 rddata
task command_px(input integer p, input [31:0] v);
  begin csr_wr(pi_base(p), v); csr_wr(pi_base(p) + 4, 1); end
endtask
task pix_address_write(input integer p, input [31:0] v); begin csr_wr(pi_base(p) + 8, v); end endtask
task pix_baddress_write(input integer p, input [31:0] v); begin csr_wr(pi_base(p) + 12, v); end endtask
task pix_wrdata_write(input integer p, input [31:0] v); begin csr_wr(pi_base(p) + 16, v); end endtask
task pix_rddata_read(input integer p, output [31:0] v); begin csr_rd(pi_base(p) + 20, v); end endtask
integer rdphase_v = SDRAM_PHY_RDPHASE, wrphase_v = SDRAM_PHY_WRPHASE;
task command_p0(input [31:0] v); begin command_px(0, v); end endtask
task command_prd(input [31:0] v); begin command_px(rdphase_v, v); end endtask
task command_pwr(input [31:0] v); begin command_px(wrphase_v, v); end endtask

// ---- sdram_mode_register_write(), sdram_software_control_on/off() ---------------------------------------------------
task mode_register_write(input integer reg_, input integer value);
  begin
    pix_address_write(0, value); pix_baddress_write(0, reg_);
    command_p0(DFII_COMMAND_RAS | DFII_COMMAND_CAS | DFII_COMMAND_WE | DFII_COMMAND_CS);
  end
endtask
task software_control_on;
  reg [31:0] prev;
  begin
    csr_rd(CSR_DFII_CONTROL, prev);
    if (prev != (DFII_CONTROL_CKE | DFII_CONTROL_ODT | DFII_CONTROL_RESET_N)) begin
      csr_wr(CSR_DFII_CONTROL, DFII_CONTROL_CKE | DFII_CONTROL_ODT | DFII_CONTROL_RESET_N);
      if (verbose) $display("[%0t] Switching SDRAM to software control.", $time);
    end
    csr_wr(CSR_EN_VTC, 0);
  end
endtask
task software_control_off;
  reg [31:0] prev;
  begin
    csr_rd(CSR_DFII_CONTROL, prev);
    if (prev != DFII_CONTROL_SEL) begin
      csr_wr(CSR_DFII_CONTROL, DFII_CONTROL_SEL);
      if (verbose) $display("[%0t] Switching SDRAM to hardware control.", $time);
    end
    csr_wr(CSR_EN_VTC, 1);
  end
endtask

// ---- init_sequence() of the generated sdram_phy.h ----------------------------------------------------------------------
task init_sequence;
  begin
    pix_address_write(0, 0); pix_baddress_write(0, 0);                       // Release reset
    csr_wr(CSR_DFII_CONTROL, DFII_CONTROL_ODT | DFII_CONTROL_RESET_N);
    if (verbose) $display("[%0t]   RESET_n released", $time);
    repeat (10) @(posedge user_clk); dram_pwr = 1;                            // bench: board pull-downs let go once RESET_n is high with CKE low
    repeat (INIT_WAIT_RESET) @(posedge user_clk);                            // cdelay(50000)
    pix_address_write(0, 0); pix_baddress_write(0, 0);                       // Bring CKE high
    csr_wr(CSR_DFII_CONTROL, DFII_CONTROL_CKE | DFII_CONTROL_ODT | DFII_CONTROL_RESET_N);
    repeat (INIT_WAIT_CKE) @(posedge user_clk);                              // cdelay(10000)
    if (verbose) $display("[%0t]   MRS sequence start", $time);
    pix_address_write(0, 'h0);   pix_baddress_write(0, 3); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CAS|DFII_COMMAND_WE|DFII_COMMAND_CS);  // MR3
    pix_address_write(0, 'h0);   pix_baddress_write(0, 6); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CAS|DFII_COMMAND_WE|DFII_COMMAND_CS);  // MR6
    pix_address_write(0, 'h400); pix_baddress_write(0, 5); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CAS|DFII_COMMAND_WE|DFII_COMMAND_CS);  // MR5
    pix_address_write(0, 'h0);   pix_baddress_write(0, 4); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CAS|DFII_COMMAND_WE|DFII_COMMAND_CS);  // MR4
    pix_address_write(0, 'h200); pix_baddress_write(0, 2); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CAS|DFII_COMMAND_WE|DFII_COMMAND_CS);  // MR2, CWL=9
    pix_address_write(0, 'h301); pix_baddress_write(0, 1); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CAS|DFII_COMMAND_WE|DFII_COMMAND_CS);  // MR1
    pix_address_write(0, 'h310); pix_baddress_write(0, 0); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CAS|DFII_COMMAND_WE|DFII_COMMAND_CS);  // MR0, CL=11, BL=8
    if (verbose) $display("[%0t]   MR0 done", $time);
    cdelay(200);
    pix_address_write(0, 'h400); pix_baddress_write(0, 0); command_p0(DFII_COMMAND_WE|DFII_COMMAND_CS);                                    // ZQCL
    cdelay(200);
  end
endtask

// ---- accessors.c: per-mi delay/bitslip actions --------------------------------------------------------------------
task act_do(input integer mi, input integer act);       // sdram_leveling_action(): select, action, deselect
  reg [31:0] c; integer dq_count;
  begin
    csr_wr(CSR_DLY_SEL, 1 << mi);
    case (act)
      A_READ_RST_DLY:   csr_wr(CSR_RDLY_DQ_RST, 1);                      // read_rst_dq_delay
      A_READ_INC_DLY:   csr_wr(CSR_RDLY_DQ_INC, 1);                      // read_inc_dq_delay
      A_READ_RST_BS:    csr_wr(CSR_RDLY_BS_RST, 1);                      // read_rst_dq_bitslip
      A_READ_INC_BS:    csr_wr(CSR_RDLY_BS, 1);                          // read_inc_dq_bitslip
      A_WRITE_RST_BS:   csr_wr(CSR_WDLY_BS_RST, 1);                      // write_rst_dq_bitslip
      A_WRITE_INC_BS:   csr_wr(CSR_WDLY_BS, 1);                          // write_inc_dq_bitslip
      A_WRITE_INC_DELAY: begin                                            // write_inc_delay = dq inc + dqs inc
        csr_wr(CSR_WDLY_DQ_INC, 1); cdelay(100); csr_wr(CSR_WDLY_DQS_INC, 1); cdelay(100);
      end
      A_WRITE_RST_DELAY: begin                                            // write_rst_delay (USDDRPHY/USPDDRPHY variant)
        csr_rd(CSR_WDLY_DQS_CNT, c); dq_count = c;                        // write_rst_dq_delay: wrap DQ round to 512
        while (dq_count != DELAYS) begin csr_wr(CSR_WDLY_DQ_INC, 1); cdelay(100); dq_count = dq_count + 1; end
        csr_rd(CSR_WDLY_DQS_CNT, c);                                      // write_rst_dqs_delay: wrap DQS round to 0
        while (c != 0) begin csr_wr(CSR_WDLY_DQS_INC, 1); cdelay(100); csr_rd(CSR_WDLY_DQS_CNT, c); end
      end
    endcase
    csr_wr(CSR_DLY_SEL, 0);
  end
endtask
task act_rep(input integer mi, input integer act, input integer n);
  integer k;
  begin for (k = 0; k < n; k = k + 1) act_do(mi, act); end
endtask

// ---- sdram_mpr_set() / sdram_mpr_check_module() / sdram_write_read_check_test_pattern() ----------------------------------
integer mpr_mode = 0;
reg [7:0] mpr_patterns [0:2];
initial begin mpr_patterns[0] = 8'h55; mpr_patterns[1] = 8'h33; mpr_patterns[2] = 8'h0f; end
task mpr_set(input integer enable);
  begin mode_register_write(3, SDRAM_DDR4_MR3 | (enable ? (1 << 2) : 0)); cdelay(200); end
endtask
task mpr_check_module(input integer mi, output integer errors);
  integer p, mpr, pebo, nebo; reg [31:0] w; reg [7:0] pos, neg, tp, tn;
  begin
    errors = 0; pebo = mi; nebo = mi + 2;                          // DFII_PIX_DATA_BYTES = 4, XDR = 2
    for (mpr = 0; mpr < 3; mpr = mpr + 1) begin
      pix_address_write(rdphase_v, 0); pix_baddress_write(rdphase_v, mpr);
      command_prd(DFII_COMMAND_CAS | DFII_COMMAND_CS | DFII_COMMAND_RDDATA);
      cdelay(15);
      for (p = 0; p < PHASES; p = p + 1) begin
        pos = mpr_patterns[mpr][7 - 2*p]     ? 8'hff : 8'h00;
        neg = mpr_patterns[mpr][7 - 2*p - 1] ? 8'hff : 8'h00;
        pix_rddata_read(p, w); tp = w >> (8 * pebo); tn = w >> (8 * nebo);
        errors = errors + popcount(pos ^ tp) + popcount(neg ^ tn);
      end
    end
  end
endtask
reg [31:0] lfsr_prv;
task lfsr_step; begin
  lfsr_prv = (lfsr_prv >> 1) ^ ((lfsr_prv[0]) ? LFSR32_TAPS : 32'h0);
end endtask
task activate_test_row; begin pix_address_write(0, 0); pix_baddress_write(0, 0); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_CS); cdelay(15); end endtask
task precharge_test_row; begin pix_address_write(0, 0); pix_baddress_write(0, 0); command_p0(DFII_COMMAND_RAS|DFII_COMMAND_WE|DFII_COMMAND_CS); cdelay(15); end endtask
task wr_rd_check(input integer mi, input integer seed, output integer errors);
  integer p, i, bit_, pebo, nebo; reg [7:0] value; reg [31:0] prs [0:PHASES-1]; reg [31:0] w; reg [7:0] tp, tn, ep, en;
  begin
    if (mpr_mode) mpr_check_module(mi, errors);
    else begin
      lfsr_prv = seed;                                                   // Generate pseudo-random sequence
      for (p = 0; p < PHASES; p = p + 1) begin
        prs[p] = 0;
        for (i = 0; i < 4; i = i + 1) begin
          value = 0;
          for (bit_ = 0; bit_ < 8; bit_ = bit_ + 1) begin lfsr_step; value[bit_] = lfsr_prv[0]; end
          prs[p][8*i +: 8] = value;
        end
      end
      activate_test_row;
      for (p = 0; p < PHASES; p = p + 1) pix_wrdata_write(p, prs[p]);
      pix_address_write(wrphase_v, 0); pix_baddress_write(wrphase_v, 0);
      command_pwr(DFII_COMMAND_CAS | DFII_COMMAND_WE | DFII_COMMAND_CS | DFII_COMMAND_WRDATA);
      cdelay(15);
      pix_address_write(rdphase_v, 0); pix_baddress_write(rdphase_v, 0);
      command_prd(DFII_COMMAND_CAS | DFII_COMMAND_CS | DFII_COMMAND_RDDATA);
      cdelay(15);
      precharge_test_row;
      errors = 0; pebo = mi; nebo = mi + 2;
      for (p = 0; p < PHASES; p = p + 1) begin
        pix_rddata_read(p, w);
        ep = prs[p] >> (8 * pebo); en = prs[p] >> (8 * nebo); tp = w >> (8 * pebo); tn = w >> (8 * nebo);
        errors = errors + popcount(ep ^ tp) + popcount(en ^ tn);
      end
    end
  end
endtask
integer seed_array [0:2];
initial begin seed_array[0] = 42; seed_array[1] = 84; seed_array[2] = 36; end
task run_test_pattern_seeds(input integer mi, input integer seed_count, output integer errors);
  integer i, e;
  begin
    errors = 0;
    for (i = 0; i < seed_count; i = i + 1) begin wr_rd_check(mi, seed_array[i], e); errors = errors + e; end
  end
endtask
task run_test_pattern(input integer mi, output integer errors); begin run_test_pattern_seeds(mi, 3, errors); end endtask

