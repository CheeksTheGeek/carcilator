// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// ptile_rp_ref: a ROOT PORT application for the Intel P-tile Avalon-ST IP for PCI Express in Root Port mode (the x4 ports of the 4x4 bifurcation, guide 683059
// Tbl 10 Configuration Mode 2: "RP/BP"), docs/ref/intel_ptile_ports.md, rules docs/ref/intel_ptile_rules.md. Written from scratch from the guide's port and rule
// tables; no vendor model, example design or IP file was used. A SIMULATION reference: the user's logic is the root port, the IP model is the device behind it
// (crates/ptile-carc/src/rp.rs: a 64 KiB BAR0 RAM, a DMA engine behind the register window at BAR0 + 0xF000).
//
// What it does, in order (every step is a check):
//  1. waits for the link, then programs its own configuration space through the Hard IP reconfiguration interface (guide 4.12: "in Root Port mode the
//     application logic uses the Hard IP reconfiguration interface to access its PCIe configuration space"): primary / secondary / subordinate bus, Memory
//     Base / Limit (a 1 MB window per port), Command, Max Payload Size; reads them back; tl_cfg_ctl_o must report the Max Payload Size (guide Tbl 74);
//  2. enumerates the device with Type 0 configuration requests on the TX interface (requester ID 0: the IP supplies the Root Port's): Vendor ID, class code,
//     BAR0 sizing and assignment (inside the window), Command (memory space, bus master), Device Control (MPS, MRRS);
//  3. BAR0 access: a 24-DW memory write and read back (the device completes at 64-byte boundaries: two completions);
//  4. DMA, twice (256 and 2048 bytes): it fills "system memory" (64 KiB: the address space of the device's DMA is memory[addr[15:0]]), programs SRC / LEN / DST /
//     the interrupt address and starts the device; the device's memory reads are answered with completions split at 64 bytes, its memory writes land in the memory
//     model, the message-signalled interrupt is a memory write to the programmed address; it checks the written-back data, the data in the device's RAM and
//     the status;
//  5. writes TEST_DONE (errors [15:0], checks [31:16]): the shell prints the verdict.
// P-tile and R-tile steps (parameters AER, HP; CRED: TX credit gating of the P-tile): the device's error messages and INTx and the hot plug inputs through the Root Port's AER / Slot registers and irq_status_o; faults 45 (a hot plug event never
// serviced: RT-HP-01), 46 (an AER root error never serviced: RT-AE-01).
// Faults (+PTILE_FAULT=<n>, +PTILE_FAULT_PORT=<port>): 4 a write above Max Payload Size (PT-ID-03), 5 a tag reused while outstanding (PT-ID-02),
// 40 a non-zero requester ID field (PT-RP-01), 41 a configuration request for the wrong bus (PT-RP-02), 42 a memory write outside the Memory Base / Limit window (PT-RP-03),
// 45 / 46 a hot plug event / an AER error never serviced (PT-HP-01 / PT-AE-01 and the R-tile's RT-HP-01 / RT-AE-01), 47 a TX TLP sent without the credits the IP granted (PT-CR-05).
`timescale 1ps/1ps

module ptile_rp_ref #(
  parameter integer SDW = 4,                 // data DWs per segment: 4 (the x4 core's 128-bit bus), 8
  parameter integer PORTID = 0,
  parameter integer TLCFG = 1,               // 1: the tl_cfg_* bus reports the Max Payload Size and bus master enable (P-tile Tbl 74); 0: no such bus (the R-tile: rtl/rtile_rp_ref)
  parameter integer AER = 0,                 // 1: the Root Port's AER / legacy interrupt steps (R-tile: errors and INTx from the device, Root Error Status, irq_status_o)
  parameter integer HP = 0,                  // 1: the hot plug steps (R-tile `sys_*` inputs, Slot Status, irq_status_o); needs the shell's hot plug interface
  parameter integer CRED = 0,                // 1: the application tracks the TX credits of tx_cdts_limit (P-tile guide 4.4.7: a TLP starts only when the link partner's limits cover it; +PTILE_FAULT=47 sends without)
  parameter integer HPCHG = 0,
  parameter integer SLOT = 0,                // 1 (with HP): Slot Control indicator / power controller commands and their completion (R-tile Root Port)
  parameter integer UEC = 0,                 // 1: the Root Port's own uncorrectable / correctable errors (poisoned TLP, unexpected completion, advisory non-fatal)
  parameter integer PM = 0,                  // 1: PME_Turn_Off and a hot reset (apps_pm_xmt_turnoff_i, app_init_rst_i)               // 1: the P-tile's hot plug inputs have the *_chged_i events (Tbl 70): the application pulses them with the state changes
  parameter [20:0] LITE_ST = 21'h1310,
  parameter integer BP = 0,                  // 1: TL Bypass Downstream (R-tile guide 3.3): the application is the Transaction Layer of a downstream port, its requester ID is its own (not 0: the IP
                                             // translates nothing), its own configuration registers are not programmed through hip_reconfig (they are the application's); the Lite space is checked
  parameter integer RID = -1                 // >= 0: the requester ID every completion the root port receives must carry (the R-tile IP's 00:0<port>.0 translation, 8 * port)
) (
  input  wire clk,
  input  wire reset_status_n,
  input  wire link_up,
  // RX (from the IP)
  input  wire [SDW*32-1:0] rx_st_data,
  input  wire [127:0]      rx_st_hdr,
  input  wire              rx_st_sop,
  input  wire              rx_st_eop,
  input  wire              rx_st_valid,
  input  wire [(SDW == 8 ? 3 : 2)-1:0] rx_st_empty,
  output wire              rx_st_ready,
  // TX (to the IP)
  output reg  [SDW*32-1:0] tx_st_data,
  output reg  [127:0]      tx_st_hdr,
  output reg  [31:0]       tx_st_tlp_prfx,
  output reg               tx_st_sop,
  output reg               tx_st_eop,
  output reg               tx_st_valid,
  input  wire              tx_st_ready,
  // configuration output
  input  wire [15:0] tl_cfg_ctl,
  input  wire [4:0]  tl_cfg_add,
  input  wire [2:0]  tl_cfg_func,
  // Hard IP reconfiguration interface (Avalon-MM, 8-bit)
  output reg  [20:0] hip_address,
  output reg         hip_read,
  output reg         hip_write,
  output reg  [7:0]  hip_writedata,
  input  wire [7:0]  hip_readdata,
  input  wire        hip_readdatavalid,
  input  wire        hip_waitrequest,
  // TX credit limits (P-tile Tbl 57; CRED = 1)
  input  wire [15:0] tx_cdts_limit = 16'h0,
  input  wire [2:0]  tx_cdts_idx = 3'b0,
  // irq_status_o / int_status_o and the hot plug inputs of the IP
  input  wire        irq_status = 1'b0,
  output reg         sys_atten, sys_pwrfault, sys_cmdcpl, sys_predet, sys_mrl, sys_emi, sys_mrlchg, sys_predchg,
  output reg         pm_turnoff, init_rst
);
  localparam integer SW = SDW * 32;
  localparam [63:0] BAR = 64'h8000_0000 + (PORTID << 20);
  localparam [15:0] RQID = (BP != 0) ? (16'h0100 + PORTID * 8) : 16'h0;   // the requester ID the application puts in every request header
  localparam [63:0] SYS = 64'h1000_1000;      // the device's DMA source in "system memory"
  localparam [63:0] MSI_ADDR = 64'hFEE0_0000;

  integer FAULT, FPORT;
  initial begin
    if (!$value$plusargs("PTILE_FAULT=%d", FAULT)) FAULT = 0;
    if (!$value$plusargs("PTILE_FAULT_PORT=%d", FPORT)) FPORT = 0;
    if (FPORT != PORTID) FAULT = 0;
  end

  assign rx_st_ready = 1'b1;
  wire rst = ~reset_status_n | (~link_up && FAULT != 54);   // FAULT 54: the application keeps running while the link is down after a hot reset

  integer checks, errors;
  initial begin checks = 0; errors = 0; end
  task automatic chk(input ok, input [1023:0] what);
    begin
      checks = checks + 1;
      if (!ok) begin errors = errors + 1; $display("PCIE4: ***Error --- rp_ref (port %0d): %0s", PORTID, what); end
    end
  endtask

  // ---------------------------------------------------------------- memory model of the root port ("system memory")
  reg [31:0] mem [0:16383];
  integer mi;
  initial for (mi = 0; mi < 16384; mi = mi + 1) mem[mi] = 32'h0;

  // ---------------------------------------------------------------- tl_cfg values
  reg [15:0] cfgv [0:31];
  integer ci;
  initial for (ci = 0; ci < 32; ci = ci + 1) cfgv[ci] = 16'h0;
  always @(posedge clk) if (tl_cfg_func == 3'd0) cfgv[tl_cfg_add] <= tl_cfg_ctl;

  // ---------------------------------------------------------------- RX: assemble the TLPs the device sent
  localparam [1:0] K_IGN = 2'd0, K_MWR = 2'd1, K_MRD = 2'd2, K_CPL = 2'd3;
  reg [1:0]  r_kind;
  reg [13:0] r_idx;            // memory DW index of the first data DW
  reg [10:0] r_got;
  reg [63:0] r_addr;
  reg [11:0] r_bc;
  reg [1:0]  r_low;
  reg        r_hd, c_hd;
  reg [9:0]  r_len;
  integer    msi_cnt, cpl_cnt, rid_bad;
  initial begin msi_cnt = 0; cpl_cnt = 0; rid_bad = 0; end
  reg [31:0] msi_data_seen;
  // completion jobs for the device's reads (a FIFO of chunks of at most 64 bytes)
  reg [13:0] j_idx [0:31];
  reg [4:0]  j_ndw [0:31];
  reg [7:0]  j_tag [0:31];
  reg [15:0] j_rid [0:31];
  reg [11:0] j_bc  [0:31];
  reg [6:0]  j_low [0:31];
  reg [5:0]  j_wp, j_rp;
  // the application's own reads: completions land here
  reg [31:0] rdbuf [0:255];
  integer    rd_n;
  reg        rd_done;
  integer    k, nvalid, rem, ch, got_b;
  reg [9:0]  c_len;
  reg [63:0] c_addr;
  reg [13:0] c_idx;
  reg [1:0]  c_kind;
  reg [6:0]  lo;
  reg [11:0] c_bc;
  reg [1:0]  c_low;
  reg [10:0] g0;
  reg [13:0] i0;
  reg [5:0]  wp_v;

  wire [2:0] h_fmt = rx_st_hdr[127:125];
  wire [4:0] h_typ = rx_st_hdr[124:120];
  always @(posedge clk) begin
    if (rst) begin
      r_kind <= K_IGN; j_wp <= 6'd0; rd_n = 0; rd_done <= 1'b0; r_got <= 11'd0;
    end else if (rx_st_valid) begin
      nvalid = rx_st_eop ? (SDW - rx_st_empty) : SDW;
      if (rx_st_sop) begin
        c_len = rx_st_hdr[105:96];
        c_addr = h_fmt[0] ? {rx_st_hdr[63:32], rx_st_hdr[31:0]} : {32'h0, rx_st_hdr[63:32]};
        c_bc = rx_st_hdr[75:64];
        c_low = rx_st_hdr[33:32];
        c_hd = h_fmt[1];
        c_kind = (h_typ == 5'b00000 && h_fmt[1]) ? K_MWR : (h_typ == 5'b00000) ? K_MRD : (h_typ == 5'b01010) ? K_CPL : K_IGN;
        // TL Bypass: the probes of the receive filter (crates/ptile-carc/src/bpf.rs: memory requests at 0xE00xxxxx, completions with a tag of 0xF0 and above) are not the application's traffic
        if (BP != 0 && ((c_kind == K_MWR || c_kind == K_MRD) && c_addr[31:20] == 12'hE00 || c_kind == K_CPL && rx_st_hdr[47:40] >= 8'hF0)) c_kind = K_IGN;
        g0 = 11'd0;
        i0 = c_addr[15:2];
        r_hd <= c_hd; r_kind <= c_kind; r_addr <= c_addr; r_len <= c_len; r_bc <= c_bc; r_low <= c_low; r_idx <= i0;
        if (c_kind == K_MRD) begin
          // a memory read of the device: completions of at most 64 bytes, split at 64-byte boundaries
          rem = (c_len == 10'd0) ? 4096 : int'({c_len, 2'b00});
          lo = c_addr[6:0];
          wp_v = j_wp;
          while (rem > 0) begin
            ch = 64 - lo[5:0];
            if (ch > rem) ch = rem;
            j_idx[wp_v[4:0]] <= i0; j_ndw[wp_v[4:0]] <= 5'(ch / 4); j_tag[wp_v[4:0]] <= rx_st_hdr[79:72]; j_rid[wp_v[4:0]] <= rx_st_hdr[95:80];
            j_bc[wp_v[4:0]] <= (rem == 4096) ? 12'd0 : rem[11:0]; j_low[wp_v[4:0]] <= lo;
            wp_v = wp_v + 6'd1;
            rem = rem - ch; i0 = i0 + 14'(ch / 4); lo = 7'(lo + 7'(ch)); // Lower Address: low 7 bits of each completion's first byte (PCIe Base 6.0 2.3.1.1)
          end
          j_wp <= wp_v;
          i0 = c_addr[15:2];
        end
      end else begin
        c_hd = r_hd; c_kind = r_kind; c_addr = r_addr; c_len = r_len; c_bc = r_bc; c_low = r_low; g0 = r_got; i0 = r_idx;
      end
      if (c_kind == K_MWR) begin
        for (k = 0; k < SDW; k = k + 1) if (k < nvalid) mem[i0 + g0 + k] <= rx_st_data[32*k +: 32];
        if (rx_st_eop && c_addr == MSI_ADDR) begin msi_cnt = msi_cnt + 1; msi_data_seen <= rx_st_data[31:0]; end
      end
      if (c_kind == K_CPL) begin
        if (rx_st_sop && RID >= 0 && rx_st_hdr[63:48] != RID) rid_bad = rid_bad + 1;
        for (k = 0; k < SDW; k = k + 1) if (k < nvalid && c_hd) begin rdbuf[rd_n] = rx_st_data[32*k +: 32]; rd_n = rd_n + 1; end
        // the last completion of a read: its Byte Count is what this completion carries
        got_b = {c_len, 2'b00} - c_low;
        if (rx_st_eop && ((c_bc == 12'd0 ? 4096 : int'(c_bc)) <= got_b)) rd_done <= 1'b1;
        if (rx_st_eop) cpl_cnt = cpl_cnt + 1;
      end
      r_got <= rx_st_eop ? 11'd0 : 11'(g0 + nvalid);
    end
  end

  // ---------------------------------------------------------------- TX credits (CRED = 1; guide 4.4.7 Tbl 57: cumulative limits, header types 12 bits, one type per cycle in TDM order)
  // counters 0..2 = PH NPH CPLH, 3..5 = PD NPD CPLD (tdm idx 000 001 010 100 101 110). A first limit of half the counter range or more is an infinite grant.
  reg [15:0] cr_lim [0:5];
  reg [15:0] cr_cs  [0:5];
  reg [5:0]  cr_inf, cr_seen;
  integer    crk, crk2;
  reg [3:0]  cr_k;
  reg [15:0] cr_val;
  initial begin for (crk = 0; crk < 6; crk = crk + 1) begin cr_lim[crk] = 16'h0; cr_cs[crk] = 16'h0; end cr_inf = 6'h0; cr_seen = 6'h0; end
  always @(posedge clk) begin
    if (rst) begin
      cr_seen <= 6'h0; cr_inf <= 6'h0;
      for (crk = 0; crk < 6; crk = crk + 1) cr_lim[crk] <= 16'h0;
    end else if (CRED != 0) begin
      case (tx_cdts_idx)
        3'b000: cr_k = 4'd0; 3'b001: cr_k = 4'd1; 3'b010: cr_k = 4'd2; 3'b100: cr_k = 4'd3; 3'b101: cr_k = 4'd4; 3'b110: cr_k = 4'd5;
        default: cr_k = 4'd15;
      endcase
      if (cr_k < 4'd6) begin
        cr_val = (cr_k < 4'd3) ? {4'h0, tx_cdts_limit[11:0]} : tx_cdts_limit;
        cr_lim[cr_k] <= cr_val;
        if (!cr_seen[cr_k]) begin cr_seen[cr_k] <= 1'b1; cr_inf[cr_k] <= (cr_val >= ((cr_k < 4'd3) ? 16'h0800 : 16'h8000)); end
      end
    end
  end
  // the class and credits of the header the script / the completion job is about to send
  function [1:0] hdr_cls(input [127:0] h);
    reg [4:0] ty; reg [2:0] f;
    begin
      f = h[127:125]; ty = h[124:120];
      hdr_cls = (ty == 5'b01010 || ty == 5'b01011) ? 2'd2 : ((ty == 5'b00000 && f[1]) || ty[4:3] == 2'b10) ? 2'd0 : 2'd1;
    end
  endfunction
  function [10:0] hdr_dc(input [127:0] h);
    reg [2:0] f; reg [10:0] len;
    begin
      f = h[127:125]; len = (h[105:96] == 10'd0) ? 11'd1024 : {1'b0, h[105:96]};
      hdr_dc = (f[1] && f != 3'b100) ? ((len + 11'd3) >> 2) : 11'd0;
    end
  endfunction
  function cr_ok(input [127:0] h);
    reg [1:0] cl; reg [15:0] ah, ad;
    begin
      cl = hdr_cls(h);
      ah = (cr_lim[cl] - cr_cs[cl]) & 16'h0fff;
      ad = cr_lim[3 + cl] - cr_cs[3 + cl];
      cr_ok = (CRED == 0) || (FAULT == 47) || ((cr_inf[cl] || ah >= 16'd1) && (cr_inf[3 + cl] || ad >= {5'h0, hdr_dc(h)}));
    end
  endfunction

  // ---------------------------------------------------------------- TX engine: the script's TLPs and the completions for the device's reads
  reg [127:0] txh;
  reg [31:0]  txd [0:1023];
  integer     txn;
  reg         txgo;
  reg         txbusy;
  reg [2:0]   rdy_sh;
  reg         t_open, t_job;
  integer     t_ndw, t_slot, tn;
  reg [127:0] t_hdr;
  reg [13:0]  t_jidx;
  initial begin txgo = 1'b0; txbusy = 1'b0; t_open = 1'b0; t_job = 1'b0; j_rp = 6'd0; tx_st_valid = 1'b0; tx_st_sop = 1'b0; tx_st_eop = 1'b0; tx_st_tlp_prfx = 32'h0; end
  always @(posedge clk) begin
    rdy_sh <= {rdy_sh[1:0], tx_st_ready};
    tx_st_valid <= 1'b0; tx_st_sop <= 1'b0; tx_st_eop <= 1'b0;
    if (rst) begin
      t_open <= 1'b0; txbusy <= 1'b0; j_rp <= 6'd0; rdy_sh <= 3'b0;
      for (crk2 = 0; crk2 < 6; crk2 = crk2 + 1) cr_cs[crk2] <= 16'h0;
    end else begin
      if (!t_open) begin
        if (txgo && !txbusy && cr_ok(txh)) begin
          cr_cs[hdr_cls(txh)] <= cr_cs[hdr_cls(txh)] + 16'd1; cr_cs[3 + hdr_cls(txh)] <= cr_cs[3 + hdr_cls(txh)] + {5'h0, hdr_dc(txh)};
          txbusy <= 1'b1; t_open <= 1'b1; t_job <= 1'b0; t_hdr <= txh; t_ndw = txn; t_slot = 0;
        end else if (j_rp != j_wp && !txbusy) begin
          // a completion for a read of the device
          t_open <= 1'b1; t_job <= 1'b1; t_jidx <= j_idx[j_rp[4:0]]; t_ndw = int'(j_ndw[j_rp[4:0]]); t_slot = 0;
          t_hdr <= {32'h4a00_0000 | {27'h0, j_ndw[j_rp[4:0]]}, {16'h0, 3'b000, 1'b0, j_bc[j_rp[4:0]]}, j_rid[j_rp[4:0]], j_tag[j_rp[4:0]], 1'b0, j_low[j_rp[4:0]], 32'h0};
          j_rp <= j_rp + 6'd1;
        end
      end else if (rdy_sh[1] || FAULT == 54) begin
        // one slot per cycle, valid only in ready cycles
        tx_st_valid <= 1'b1; tx_st_sop <= (t_slot == 0); tx_st_hdr <= (t_slot == 0) ? t_hdr : 128'h0;
        for (tn = 0; tn < SDW; tn = tn + 1)
          tx_st_data[32*tn +: 32] <= (t_slot * SDW + tn < t_ndw) ? (t_job ? mem[t_jidx + t_slot * SDW + tn] : txd[t_slot * SDW + tn]) : 32'h0;
        if ((t_slot + 1) * SDW >= t_ndw) begin tx_st_eop <= 1'b1; t_open <= 1'b0; txbusy <= 1'b0; end
        t_slot = t_slot + 1;
      end
    end
    if (txgo && txbusy) txgo <= 1'b0;
  end

  // ---------------------------------------------------------------- the script
  reg [7:0] tag;
  initial tag = 8'd0;
  task automatic wait_clk(input integer n);
    integer q;
    begin for (q = 0; q < n; q = q + 1) @(posedge clk); end
  endtask
  // a TLP on the TX interface; waits until the engine has sent it
  task automatic post(input [127:0] h, input integer ndw);
    begin
      txh = h; txn = ndw;
      @(posedge clk); txgo = 1'b1;
      @(posedge clk);
      while (txgo) @(posedge clk);
      while (txbusy) @(posedge clk);
    end
  endtask
  function [127:0] mwr_hdr(input [63:0] a, input integer ndw);
    mwr_hdr = {(a >> 32 != 0 ? 3'b011 : 3'b010), 5'b00000, 14'h0, ndw[9:0],
               RQID, 8'h0, (ndw == 1 ? 4'h0 : 4'hf), 4'hf,
               (a >> 32 != 0 ? a[63:32] : a[31:0]), (a >> 32 != 0 ? a[31:0] : 32'h0)};
  endfunction
  function [127:0] mrd_hdr(input [63:0] a, input integer ndw, input [7:0] tg);
    mrd_hdr = {(a >> 32 != 0 ? 3'b001 : 3'b000), 5'b00000, 14'h0, ndw[9:0],
               RQID, tg, (ndw == 1 ? 4'h0 : 4'hf), 4'hf,
               (a >> 32 != 0 ? a[63:32] : a[31:0]), (a >> 32 != 0 ? a[31:0] : 32'h0)};
  endfunction
  // a Type 0 configuration request to bus `bus`, device 0, function 0, register (byte offset) `reg_`
  function [127:0] cfg_hdr(input wr, input [7:0] bus, input [11:0] reg_, input [7:0] tg);
    cfg_hdr = {(wr ? 3'b010 : 3'b000), 5'b00100, 14'h0, 10'd1,
               RQID, tg, 4'h0, 4'hf,
               bus, 5'b0, 3'b0, 4'h0, reg_[11:2], 2'b00, 32'h0};
  endfunction
  // wait for the completion(s) of the read just posted: `n` DWs in rdbuf
  task automatic wait_read(input integer n);
    integer to;
    begin
      to = 0;
      while (!rd_done && to < 200000) begin @(posedge clk); to = to + 1; end
      chk(rd_done, "read completion timeout");
      chk(rd_n == n, "read completion data count");
    end
  endtask
  task automatic cfg_read(input [7:0] bus, input [11:0] reg_, output [31:0] v);
    begin
      rd_n = 0; rd_done = 1'b0;
      tag = tag + 8'd1;
      post(cfg_hdr(1'b0, bus, reg_, tag), 0);
      wait_read(1);
      v = rdbuf[0];
    end
  endtask
  task automatic cfg_write(input [7:0] bus, input [11:0] reg_, input [31:0] v);
    integer c0, to;
    begin
      txd[0] = v;
      tag = tag + 8'd1;
      c0 = cpl_cnt; to = 0;
      post(cfg_hdr(1'b1, bus, reg_, tag), 1);
      while (cpl_cnt == c0 && to < 200000) begin @(posedge clk); to = to + 1; end
      chk(cpl_cnt != c0, "configuration write completion timeout");
    end
  endtask
  task automatic mem_read(input [63:0] a, input integer ndw);
    begin
      rd_n = 0; rd_done = 1'b0;
      tag = tag + 8'd1;
      post(mrd_hdr(a, ndw, tag), 0);
      wait_read(ndw);
    end
  endtask
  // a memory read the device answers Unsupported Request (no data): wait for the completion
  task automatic mem_read_ur(input [63:0] a);
    integer c0, to;
    begin
      c0 = cpl_cnt; to = 0;
      tag = tag + 8'd1;
      post(mrd_hdr(a, 1, tag), 0);
      while (cpl_cnt == c0 && to < 200000) begin @(posedge clk); to = to + 1; end
      chk(cpl_cnt != c0, "the Unsupported Request completion arrived");
    end
  endtask
  task automatic bar_write(input [15:0] off, input [31:0] v);
    begin txd[0] = v; post(mwr_hdr(BAR + off, 1), 1); end
  endtask
  task automatic rc_write(input [20:0] a, input [7:0] d);
    begin
      hip_address = a; hip_writedata = d; hip_write = 1'b1;
      @(posedge clk); while (hip_waitrequest) @(posedge clk);
      hip_write = 1'b0;
      @(posedge clk); while (hip_waitrequest) @(posedge clk);
    end
  endtask
  task automatic rc_read(input [20:0] a, output [7:0] d);
    integer to;
    begin
      hip_address = a; hip_read = 1'b1;
      @(posedge clk); while (hip_waitrequest) @(posedge clk);
      hip_read = 1'b0;
      to = 0;
      while (!hip_readdatavalid && to < 100) begin @(posedge clk); to = to + 1; end
      d = hip_readdata;
      chk(hip_readdatavalid, "hip_reconfig_readdatavalid");
      @(posedge clk);
    end
  endtask

  // wait until irq_status_o is `want` (at most 20000 cycles)
  task automatic wait_irq(input want, input [1023:0] what);
    integer to;
    begin
      to = 0;
      while (irq_status !== want && to < 20000) begin @(posedge clk); to = to + 1; end
      chk(irq_status === want, what);
    end
  endtask
  task automatic pulse(input integer which);
    begin
      case (which)
        0: sys_atten = 1'b1;
        1: sys_pwrfault = 1'b1;
        default: sys_cmdcpl = 1'b1;
      endcase
      wait_clk(4);
      sys_atten = 1'b0; sys_pwrfault = 1'b0; sys_cmdcpl = 1'b0;
      wait_clk(4);
    end
  endtask

  integer i, n, dma_len, rounds, nrd;
  reg [31:0] v;
  reg [7:0] b8;
  integer msi0;
  initial begin
    sys_atten = 1'b0; sys_pwrfault = 1'b0; sys_cmdcpl = 1'b0; sys_predet = 1'b0; sys_mrl = 1'b0; sys_emi = 1'b0; sys_mrlchg = 1'b0; sys_predchg = 1'b0; pm_turnoff = 1'b0; init_rst = 1'b0;
    hip_read = 1'b0; hip_write = 1'b0; hip_address = 21'h0; hip_writedata = 8'h0; rd_n = 0; rd_done = 1'b0;
    wait (!rst);
    wait_clk(40);
    // ---- 1. the Root Port's own configuration space (TL Bypass: the application's own, not the IP's: the Lite PCIe configuration space is checked instead, Tbl 43 / 44 / 45)
    if (BP != 0) begin
      // the Link Control register of the Lite space acts on a Downstream port (PCIe Base 6.0 7.5.3.7: Retrain Link, Link Disable): ASPM reads back, Retrain Link takes the link down and brings it back
      // with Link Training set meanwhile, Link Disable holds it down until it is cleared (the application is not sending yet: nothing is lost)
      wait_clk(400);   // (the credit handshakes of both directions have finished)
      rc_write(21'h0070, 8'h03); rc_read(21'h0070, b8); chk(b8 == 8'h03, "Link Control: ASPM written back reads back");
      rc_write(21'h0070, 8'h20);
      wait_clk(20);
      chk(link_up === 1'b0, "Retrain Link: link_up_o falls");
      rc_read(21'h0073, b8); chk(b8[3] === 1'b1, "Retrain Link: Link Training (Link Status bit 11) is set while the link retrains");
      wait (link_up === 1'b1);
      wait_clk(20);
      rc_read(21'h0073, b8); chk(b8[3] === 1'b0, "Link Training is clear once the link is back");
      rc_read(21'h0070, b8); chk(b8 == 8'h00, "Retrain Link reads 0 (the byte written was 20h)");
      wait_clk(400);   // (the credit handshakes have started again and finished)
      rc_write(21'h0070, 8'h10);
      wait_clk(40);
      chk(link_up === 1'b0, "Link Disable: link_up_o falls");
      wait_clk(300);
      chk(link_up === 1'b0, "Link Disable: the link stays down");
      rc_write(21'h0070, 8'h00);
      wait (link_up === 1'b1);
      wait_clk(40);
      rc_write(21'h0044, 8'h00); rc_read(21'h0044, b8); chk(b8 == 8'h00, "Lite space: Power State D0 reads back");
      rc_read(21'h0040, b8); chk(b8 == 8'h01, "Lite space: Power Management capability ID is 01h");
      rc_read(LITE_ST + 21'd4, b8); chk(b8 == 8'h01, "TLPBYPASS_ERR_EN [7:0] resets to 01h (Tbl 43)");
      rc_read(LITE_ST, b8); chk(b8 == 8'h00, "TLPBYPASS_ERR_STATUS [7:0] resets to 0 (Tbl 44)");
      // the windows of the receive filter's probes (crates/ptile-carc/src/bpf.rs): TLPBYPASS_ERR_EN[15] (malformed TLP), then [0] (ECRC error) clear for 800 cycles each
      rc_write(LITE_ST + 21'd5, 8'h7f); rc_read(LITE_ST + 21'd5, b8); chk(b8 == 8'h7f, "TLPBYPASS_ERR_EN[15] is writable");
      wait_clk(800);
      rc_write(LITE_ST + 21'd5, 8'hff);
      rc_write(LITE_ST + 21'd4, 8'h00); rc_read(LITE_ST + 21'd4, b8); chk(b8 == 8'h00, "TLPBYPASS_ERR_EN is writable");
      wait_clk(800);
      rc_write(LITE_ST + 21'd4, 8'h01);
      wait_clk(80);
    end else begin
    rc_write(12'h18, 8'h00); rc_write(12'h19, 8'h01); rc_write(12'h1a, 8'h01);   // primary 0, secondary 1, subordinate 1
    rc_write(12'h20, {BAR[23:20], 4'h0}); rc_write(12'h21, BAR[31:24]);            // Memory Base (a 1 MB window)
    rc_write(12'h22, {BAR[23:20], 4'h0}); rc_write(12'h23, BAR[31:24]);            // Memory Limit
    rc_write(12'h68, 8'h20); rc_write(12'h69, 8'h10);                              // Device Control: Max Payload Size 256 bytes, Max Read Request Size 256
    rc_write(12'h04, 8'h07);                                                       // Command: I/O, memory space, bus master
    rc_read(12'h19, b8); chk(b8 == 8'h01, "secondary bus number reads back");
    rc_read(12'h0e, b8); chk(b8 == 8'h01, "header type 1");
    rc_read(12'h0b, b8); chk(b8 == 8'h06, "class code: bridge");
    rc_read(12'h04, b8); chk(b8 == 8'h07, "command reads back");
    wait_clk(80);
    if (TLCFG != 0) begin
      chk(cfgv[0][2:0] == 3'd1, "tl_cfg_ctl 0x00 reports Max Payload Size 256");
      chk(cfgv[0][7] == 1'b1, "tl_cfg_ctl 0x00 reports bus master enable");
    end else begin
      rc_read(12'h68, b8); chk(b8 == 8'h20, "Device Control reads back Max Payload Size 256 (no tl_cfg bus)");
      rc_read(12'h04, b8); chk(b8[2] == 1'b1, "Command reads back bus master enable (no tl_cfg bus)");
    end
    end
    // ---- 2. enumerate the device
    cfg_read((FAULT == 41) ? 8'h03 : 8'h01, 12'h000, v);
    chk(v[15:0] == 16'h1172, "device vendor ID");
    cfg_read(8'h01, 12'h008, v); chk(v[31:8] == 24'h058000, "device class code");
    cfg_write(8'h01, 12'h010, 32'hffff_ffff);
    cfg_read(8'h01, 12'h010, v); chk(v == 32'hffff_0000, "BAR0 reads back its size mask (64 KiB, 32-bit memory)");
    cfg_write(8'h01, 12'h010, BAR[31:0]);
    cfg_read(8'h01, 12'h010, v); chk(v == BAR[31:0], "BAR0 assigned");
    cfg_write(8'h01, 12'h068, 32'h0000_1020);                   // Device Control: MPS 256, MRRS 256 (PCI Express capability at 0x60)
    cfg_write(8'h01, 12'h004, 32'h0000_0006);                   // Command: memory space, bus master
    cfg_read(8'h01, 12'h004, v); chk(v[2:1] == 2'b11, "device command reads back");
    wait_clk(40);
    // ---- 3. BAR0 access
    for (i = 0; i < 24; i = i + 1) txd[i] = 32'hA5A5_0000 + (PORTID << 12) + i;
    post(mwr_hdr(BAR + 64'h120, 24), 24);
    mem_read(BAR + 64'h120, 24);
    for (i = 0; i < 24; i = i + 1) chk(rdbuf[i] == 32'hA5A5_0000 + (PORTID << 12) + i, "BAR0 read back");
    if (FAULT == 4) begin for (i = 0; i < 96; i = i + 1) txd[i] = i; post(mwr_hdr(BAR + 64'h400, 96), 96); end
    if (FAULT == 5) begin post(mrd_hdr(BAR + 64'h120, 4, 8'd77), 0); post(mrd_hdr(BAR + 64'h124, 4, 8'd77), 0); wait_clk(2000); end
    if (FAULT == 40) begin txd[0] = 32'h1; post(mwr_hdr(BAR + 64'h40, 1) | (128'h1 << 92), 1); wait_clk(500); end
    if (FAULT == 42) begin txd[0] = 32'h1; post(mwr_hdr(64'h9000_0000, 1), 1); wait_clk(500); end
    // ---- 4. DMA through the device: read system memory, write it back behind it, interrupt
    for (rounds = 0; rounds < 2; rounds = rounds + 1) begin
      dma_len = (rounds == 0) ? 256 : 2048;
      for (i = 0; i < dma_len / 4; i = i + 1) mem[SYS[15:2] + i] = 32'hC0DE_0000 + (PORTID << 12) + (rounds << 10) + i;
      for (i = 0; i < dma_len / 4; i = i + 1) mem[SYS[15:2] + dma_len / 4 + i] = 32'h0;
      bar_write(16'hF000, SYS[31:0]);                 // SRC_LO
      bar_write(16'hF004, SYS[63:32]);                // SRC_HI
      bar_write(16'hF008, dma_len);                   // LEN
      bar_write(16'hF00C, 32'h0000_0400);             // DST in BAR0
      bar_write(16'hF018, MSI_ADDR[31:0]);            // IRQ_ADDR_LO
      bar_write(16'hF01C, MSI_ADDR[63:32]);           // IRQ_ADDR_HI
      bar_write(16'hF020, 32'h4000 + PORTID);         // IRQ_DATA
      msi0 = msi_cnt;
      bar_write(16'hF010, 32'h1);                     // GO
      n = 0;
      while (msi_cnt == msi0 && n < 400000) begin @(posedge clk); n = n + 1; end
      chk(msi_cnt != msi0, "the device's interrupt (a memory write to the programmed address) arrived");
      chk(msi_data_seen == 32'h4000 + PORTID, "interrupt data");
      nrd = 0;
      for (i = 0; i < dma_len / 4; i = i + 1) if (mem[SYS[15:2] + dma_len / 4 + i] != mem[SYS[15:2] + i]) begin
        if (nrd == 0) $display("PCIE4: rp_ref (port %0d): round %0d: write-back word %0d is %h, the source %h", PORTID, rounds, i, mem[SYS[15:2] + dma_len / 4 + i], mem[SYS[15:2] + i]);
        nrd = nrd + 1;
      end
      chk(nrd == 0, "the data the device wrote back differs from its source");
      mem_read(BAR + 64'h400, dma_len / 4 > 64 ? 64 : dma_len / 4);
      nrd = 0;
      for (i = 0; i < (dma_len / 4 > 64 ? 64 : dma_len / 4); i = i + 1) if (rdbuf[i] != mem[SYS[15:2] + i]) nrd = nrd + 1;
      chk(nrd == 0, "the device's RAM holds the data it read");
      mem_read(BAR + 64'hF014, 1);
      chk(rdbuf[0][1:0] == 2'b01, "device STATUS: done, no error");
    end
    if (RID >= 0) chk(rid_bad == 0, "every completion carries the requester ID the IP gave this port");
    // ---- 4a. Advanced Error Reporting: error messages and the legacy interrupt of the device (R-tile Root Port)
    if (AER != 0) begin
      rc_read(12'h100, b8); chk(b8 == 8'h01, "AER capability ID 0001h at 0x100");
      rc_read(12'h102, b8); chk(b8[3:0] == 4'h2, "AER capability version 2");
      chk(irq_status === 1'b0, "irq_status_o is low before any error or interrupt");
      // the error is logged whatever the Root Error Command says; the interrupt needs its enable
      rc_write(12'h12c, 8'h00);
      bar_write(16'hF02C, 32'h1);                      // the device sends ERR_COR
      wait_clk(3000);
      rc_read(12'h130, b8); chk(b8 == 8'h01, "Root Error Status: ERR_COR Received");
      chk(irq_status === 1'b0, "no interrupt while the Root Error Command is disabled");
      rc_write(12'h12c, 8'h07);                        // Correctable, Non-Fatal, Fatal Error Reporting Enable
      wait_irq(1'b1, "irq_status_o rises with ERR_COR and its Root Error Command enable");
      rc_read(12'h134, b8); chk(b8 == 8'h00, "Error Source ID (ERR_COR): device number and function");
      rc_read(12'h135, b8); chk(b8 == 8'h01, "Error Source ID (ERR_COR): the device's bus number");
      rc_read(12'h6a, b8); chk(b8[0] == 1'b1, "Device Status: Correctable Error Detected");
      if (FAULT != 46) begin rc_write(12'h130, 8'h01); wait_irq(1'b0, "irq_status_o falls when Root Error Status is cleared"); end
      else wait_clk(8000);                                  // FAULT 46: the error is never serviced (RT-AE-01)
      bar_write(16'hF02C, 32'h2);                      // ERR_NONFATAL
      wait_irq(1'b1, "irq_status_o rises with ERR_NONFATAL");
      rc_read(12'h130, b8); chk(b8 == 8'h24, "Root Error Status: ERR_FATAL/NONFATAL Received and Non-Fatal Error Messages Received");
      rc_write(12'h130, 8'h24); wait_irq(1'b0, "irq_status_o falls after ERR_NONFATAL is cleared");
      bar_write(16'hF02C, 32'h3);                      // ERR_FATAL
      wait_irq(1'b1, "irq_status_o rises with ERR_FATAL");
      rc_read(12'h130, b8); chk(b8 == 8'h54, "Root Error Status: Received, First Uncorrectable Fatal, Fatal Error Messages Received");
      rc_read(12'h136, b8); chk(b8 == 8'h00, "Error Source ID (ERR_FATAL / NONFATAL): device and function");
      rc_read(12'h137, b8); chk(b8 == 8'h01, "Error Source ID (ERR_FATAL / NONFATAL): the device's bus number");
      rc_write(12'h130, 8'h54); wait_irq(1'b0, "irq_status_o falls after ERR_FATAL is cleared");
      rc_read(12'h6a, b8); chk(b8[2:0] == 3'b111, "Device Status: correctable, non-fatal and fatal error detected");
      rc_write(12'h6a, 8'h07); rc_read(12'h6a, b8); chk(b8[2:0] == 3'b000, "Device Status error bits are write-1-to-clear");
      // the device's legacy interrupt: Assert_INTA / Deassert_INTA
      bar_write(16'hF030, 32'h1); wait_irq(1'b1, "irq_status_o rises with the device's Assert_INTA");
      bar_write(16'hF030, 32'h0); wait_irq(1'b0, "irq_status_o falls with Deassert_INTA");
    end
    // ---- 4b. hot plug: the sys_* inputs set Slot Status events, the interrupt follows Slot Control
    if (HP != 0) begin
      rc_read(12'h63, b8); chk(b8[0] == 1'b1, "PCI Express Capabilities: Slot Implemented");
      rc_read(12'h74, b8); chk(b8 == 8'h5f, "Slot Capabilities: attention button, power controller, MRL sensor, attention and power indicators, hot-plug capable");
      rc_read(12'h6e, b8); chk(b8[4] == 1'b1, "Link Capabilities: Data Link Layer Link Active Reporting Capable");
      rc_write(12'h7a, 8'h1f); rc_write(12'h7b, 8'h01);   // the events of the past (the data link layer came up) are cleared
      rc_write(12'h78, 8'h3f); rc_write(12'h79, 8'h10);   // Slot Control: five event enables and the Hot-Plug Interrupt Enable, DLL State Changed Enable
      wait_clk(40);
      chk(irq_status === 1'b0, "irq_status_o low with no hot plug event pending");
      pulse(0);                                           // attention button
      wait_irq(1'b1, "irq_status_o rises with the attention button");
      rc_read(12'h7a, b8); chk(b8[0] == 1'b1, "Slot Status: Attention Button Pressed");
      if (FAULT != 45) begin rc_write(12'h7a, 8'h01); wait_irq(1'b0, "irq_status_o falls when Slot Status is cleared"); end
      else wait_clk(8000);                                // FAULT 45: the event is never serviced (RT-HP-01)
      pulse(1);                                           // power fault
      wait_irq(1'b1, "irq_status_o rises with the power fault");
      rc_read(12'h7a, b8); chk(b8[1] == 1'b1, "Slot Status: Power Fault Detected");
      rc_write(12'h7a, 8'h02); wait_irq(1'b0, "irq_status_o falls after the power fault is cleared");
      pulse(2);                                           // command completed
      wait_irq(1'b1, "irq_status_o rises with the command completed interrupt");
      rc_read(12'h7a, b8); chk(b8[4] == 1'b1, "Slot Status: Command Completed");
      rc_write(12'h7a, 8'h10); wait_irq(1'b0, "irq_status_o falls after Command Completed is cleared");
      sys_predet = 1'b1;                                  // a card is inserted
      if (HPCHG != 0) begin sys_predchg = 1'b1; wait_clk(4); sys_predchg = 1'b0; end
      wait_irq(1'b1, "irq_status_o rises with the presence change");
      rc_read(12'h7a, b8); chk(b8 == 8'h48, "Slot Status: Presence Detect Changed and Presence Detect State");
      rc_write(12'h7a, 8'h08); wait_irq(1'b0, "irq_status_o falls after Presence Detect Changed is cleared");
      rc_read(12'h7a, b8); chk(b8 == 8'h40, "Presence Detect State stays (a state, not an event)");
      sys_mrl = 1'b1;                                     // the MRL opens
      if (HPCHG != 0) begin sys_mrlchg = 1'b1; wait_clk(4); sys_mrlchg = 1'b0; end
      wait_irq(1'b1, "irq_status_o rises with the MRL sensor change");
      rc_read(12'h7a, b8); chk(b8 == 8'h64, "Slot Status: MRL Sensor Changed, MRL Sensor State, Presence Detect State");
      rc_write(12'h7a, 8'h04); wait_irq(1'b0, "irq_status_o falls after MRL Sensor Changed is cleared");
      sys_emi = 1'b1; wait_clk(100);
      rc_read(12'h7a, b8); chk(b8 == 8'he0, "Electromechanical Interlock Status follows the input");
      chk(irq_status === 1'b0, "the interlock state raises no interrupt");
      // events with the Hot-Plug Interrupt Enable cleared are logged without an interrupt
      rc_write(12'h78, 8'h1f); pulse(0); wait_clk(200);
      rc_read(12'h7a, b8); chk(b8[0] == 1'b1, "Attention Button Pressed is logged with the interrupt disabled");
      chk(irq_status === 1'b0, "irq_status_o stays low without the Hot-Plug Interrupt Enable");
      rc_write(12'h7a, 8'h01);
      sys_predet = 1'b0; sys_mrl = 1'b0; sys_emi = 1'b0;
      if (HPCHG != 0) begin sys_predchg = 1'b1; sys_mrlchg = 1'b1; wait_clk(4); sys_predchg = 1'b0; sys_mrlchg = 1'b0; end
      wait_clk(100);
      rc_write(12'h7a, 8'h0c);
    end
    // ---- 4c. hot plug commands (R-tile Root Port with the hot plug interface): Slot Control indicators and the power controller; the controller completes each command
    if (SLOT != 0 && HP != 0) begin
      rc_read(12'h74, b8); chk(b8 == 8'h5f, "Slot Capabilities: attention button, power controller, MRL sensor, attention and power indicators, hot-plug capable");
      rc_write(12'h7a, 8'h1f);
      rc_write(12'h78, 8'h5f);                            // Attention Indicator Control = on (01b): a command
      wait_clk(40);
      rc_read(12'h78, b8); chk(b8 == 8'h5f, "Slot Control reads back the attention indicator command");
      if (FAULT != 50) pulse(2);                          // the hot plug controller completes the command (FAULT 50: it never does: RT-HP-02)
      else wait_clk(8000);
      rc_read(12'h7a, b8); chk(b8[4] == 1'b1, "Slot Status: Command Completed");
      rc_write(12'h7a, 8'h10);
      rc_write(12'h79, 8'h02); pulse(2);                  // Power Indicator Control = blink (10b)
      rc_read(12'h79, b8); chk(b8[1:0] == 2'b10, "Slot Control: Power Indicator Control = blink");
      rc_write(12'h7a, 8'h10);
      rc_write(12'h79, 8'h06); pulse(2);                  // Power Controller Control = off (bit 10)
      rc_read(12'h79, b8); chk(b8[2] == 1'b1, "Slot Control: Power Controller Control = off");
      rc_write(12'h7a, 8'h10);
      rc_write(12'h79, 8'h02); pulse(2);                  // power on again
      rc_write(12'h7a, 8'h10);
      rc_write(12'h78, 8'h1f); rc_write(12'h79, 8'h00); pulse(2);   // indicators off
      rc_write(12'h7a, 8'h10);
    end
    // ---- 4d. uncorrectable and correctable errors the Root Port detects itself: its AER status registers
    if (UEC != 0) begin
      rc_write(12'h12c, 8'h07);
      bar_write(16'hF02C, 32'h4);                         // the device sends a poisoned memory write: Poisoned TLP Received (uncorrectable bit 12, non-fatal)
      wait_irq(1'b1, "irq_status_o rises with a Poisoned TLP Received (ERR_NONFATAL logged by the Root Port)");
      rc_read(12'h105, b8); chk(b8[4] == 1'b1, "Uncorrectable Error Status: Poisoned TLP Received");
      rc_read(12'h118, b8); chk(b8[4:0] == 5'd12, "Advanced Error Capabilities: First Error Pointer 12");
      rc_read(12'h130, b8); chk(b8 == 8'h24, "Root Error Status: ERR_NONFATAL received by the Root Port itself");
      rc_read(12'h6a, b8); chk(b8[1] == 1'b1, "Device Status: Non-Fatal Error Detected");
      if (FAULT != 49) begin rc_write(12'h105, 8'h10); rc_write(12'h130, 8'h24); rc_write(12'h6a, 8'h07); wait_irq(1'b0, "irq_status_o falls when the poisoned TLP's status registers are cleared"); end
      else wait_clk(8000);                                // FAULT 49: the error is never serviced (RT-AE-01)
      bar_write(16'hF02C, 32'h5);                         // the device sends a completion nobody asked for: Unexpected Completion (bit 16, non-fatal)
      wait_irq(1'b1, "irq_status_o rises with an Unexpected Completion");
      rc_read(12'h106, b8); chk(b8[0] == 1'b1, "Uncorrectable Error Status: Unexpected Completion");
      rc_write(12'h106, 8'h01); rc_write(12'h130, 8'h24); rc_write(12'h6a, 8'h07);
      wait_irq(1'b0, "irq_status_o falls when the Unexpected Completion is cleared");
      // a read the device cannot serve (beyond BAR0) is answered Unsupported Request: an Advisory Non-Fatal Error (correctable bit 13, masked by default: no ERR_COR) and Device Status Unsupported Request Detected
      mem_read_ur(BAR + 64'h10000);
      rc_read(12'h111, b8); chk(b8[5] == 1'b1, "Correctable Error Status: Advisory Non-Fatal Error");
      rc_read(12'h6a, b8); chk(b8[3] == 1'b1, "Device Status: Unsupported Request Detected");
      chk(irq_status === 1'b0, "the masked advisory error raises no interrupt");
      rc_write(12'h111, 8'h20); rc_write(12'h6a, 8'h0f);
    end
    // ---- 4e. power management and reset (R-tile Root Port): PME_Turn_Off, then a hot reset
    if (PM != 0) begin
      pm_turnoff = 1'b1; @(posedge clk);
      if (FAULT == 51) begin @(posedge clk); @(posedge clk); end   // FAULT 51: held for three cycles (RT-PM-01)
      pm_turnoff = 1'b0;
      if (FAULT == 52) begin @(posedge clk); pm_turnoff = 1'b1; @(posedge clk); pm_turnoff = 1'b0; end   // FAULT 52: pulsed again before the message was transmitted (RT-PM-02)
      wait_clk(400);
      mem_read(BAR + 64'hF034, 1); chk(rdbuf[0] == 32'd1 || FAULT == 52, "the device received the PME_Turn_Off message (and answered PME_TO_Ack)");
      bar_write(16'hF008, 32'h40);                        // a register to be reset
      wait_clk(100);                                      // (the write has left the application before the reset request)
      init_rst = 1'b1; @(posedge clk);
      if (FAULT == 53) begin @(posedge clk); @(posedge clk); end   // FAULT 53: held for three cycles (RT-RS-01)
      init_rst = 1'b0;
      if (FAULT == 54) begin post(mrd_hdr(BAR + 64'h120, 1, 8'd99), 0); wait_clk(100); end   // FAULT 54: a TLP while the link is down (RT-RS-02)
      n = 0; while (link_up && n < 2000) begin @(posedge clk); n = n + 1; end
      chk(!link_up, "link_up_o falls with the hot reset");
      n = 0; while (!link_up && n < 20000) begin @(posedge clk); n = n + 1; end
      chk(link_up, "the link comes up again after the hot reset");
      wait_clk(200);
      // the device was reset: enumerate it again, its registers are back at reset values and the BAR works
      cfg_write(8'h01, 12'h010, BAR[31:0]);
      cfg_write(8'h01, 12'h068, 32'h0000_1020);
      cfg_write(8'h01, 12'h004, 32'h0000_0006);
      wait_clk(40);
      mem_read(BAR + 64'hF008, 1); chk(rdbuf[0] == 32'd0, "the device's LEN register is back at its reset value after the hot reset");
      for (i = 0; i < 4; i = i + 1) txd[i] = 32'h5A5A_0000 + i;
      post(mwr_hdr(BAR + 64'h200, 4), 4);
      mem_read(BAR + 64'h200, 4);
      for (i = 0; i < 4; i = i + 1) chk(rdbuf[i] == 32'h5A5A_0000 + i, "BAR0 works again after the hot reset");
    end
    // ---- 5. verdict
    bar_write(16'hF024, ((checks + 1) << 16) | errors);
    wait_clk(100000);
  end
endmodule
