// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// ptile_up_ref: the TRANSACTION LAYER of an upstream port for the Intel R-tile Avalon-ST IP for PCI Express in TL Bypass Upstream mode (guide 683501 3.3, Tbl 42 "UP"):
// "the R-Tile Avalon-ST IP does not process received TLPs internally but outputs them to the user application (this includes the processing of Configuration TLPs, which are
// forwarded to the application logic)". Written from scratch from the guide; no vendor model, example design or IP file was used. A SIMULATION reference: the model is the
// root complex above it (crates/rtile-carc/src/up.rs: `RcModel` enumerates it with Type 0 Configuration TLPs, writes and reads BAR0, serves its DMA).
//
// What it implements (the single-slot P-tile style interface, one TLP slot per cycle; rtl/rtile_rp_ref with UP = 1 is the R-tile interface around it):
//  * a Type 0 configuration space: Vendor ID 0x1172 / Device ID 0xe0b0 + PORTID, Command (memory space, bus master writable), revision / class code 0x058000, BAR0 (32-bit memory,
//    64 KiB: reads back its size mask after a write of all ones), subsystem ID; every request is answered with a Completion (Successful Completion; Unsupported Request for
//    a Type 1 request and for a register it does not have reads 0): "Application logic has the responsibility to respond with a Completion TLP with a Completion code of
//    Successful Completion (SC), Unsupported Request (UR), Configuration Request Retry Status (CRS), or Completer Abort (CA)" (3.3.4.1); the Completer ID is the bus number it
//    captured from the first configuration request (PCIe Base 6.0 2.2.6.2);
//  * BAR0, 64 KiB: a 16 KiB RAM at offset 0 and registers at 0xF000: DMA source (lo, hi), length (bytes), RAM destination, write-back address (lo, hi), control (1 starts), status
//    (1 = done), interrupt address (lo, hi) / data, and the checks the application made on the Lite PCIe configuration space through hip_reconfig (errors << 16 | checks);
//  * PIO: memory writes to the RAM / registers, memory reads answered with Completions split at 64-byte boundaries (Read Completion Boundary);
//  * DMA: the application reads the host's memory (reads of at most 512 bytes, Completions reassembled by tag), stores it in its RAM, writes it back to the host (writes of at
//    most 128 bytes), then writes the interrupt data to the interrupt address (a message-signalled interrupt is a memory write);
//  * the Lite space (3.3.3): after the link is up it reads the Power Management capability and the TLPBYPASS_ERR_EN / _STATUS registers (Tbl 43 / 44) through the Hard IP
//    reconfiguration interface and checks their reset values, writes the Power State and an error status clear (write 1 to clear) and reads them back;
//  * the write-back flow of Tbl 45 ("Capability Registers to be Updated by the Application Logic via the Hard IP Reconfiguration Interface"): the application links a Power Management
//    capability (0x40), a PCI Express capability (0x60) and the AER extended capability (0x100); the registers the Lite space holds (PMCSR 0x44, Link Control / Status 0x70, the AER
//    registers 0x104..0x12B, the Secondary PCI Express .. Lane Margining store 0x140..0x23F) are READ through hip_reconfig (a Configuration read of one is answered with the bytes the
//    Lite space returns: the AER status, First Error Pointer and header log the IP logged for the malformed TLPs it dropped are read this way) and a Configuration WRITE to one is
//    completed first ("The application logic needs to prevent link programming side effects such as writing into low-power states before sending the Completion associated with the
//    request", 3.3.4.1) and then written back, byte by byte (the first byte enables), through hip_reconfig;
// Faults (+RTILE_FAULT=<n> / +PTILE_FAULT=<n>, +..._FAULT_PORT, tools/rtile/faults.py, tools/ptile/faults.py): 60 the first configuration write of the root complex is never completed (RT-BP-01), 61 the first
// write to the Power Management Control register is not written back (RT-BP-08), 62 the Power State is written back before the Completion of the write that set it (RT-BP-09).
`timescale 1ps/1ps

module ptile_up_ref #(
  parameter integer SDW = 8,                 // data DWs per slot: 8 (256-bit), 4 (the x4 ports' 128-bit bus)
  parameter integer PORTID = 0,
  parameter [20:0] LITE_ST = 21'h1310   // TLPBYPASS_ERR_STATUS (R-tile 0x1310; P-tile 0x104190), _EN four bytes above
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
  // Hard IP reconfiguration interface (Avalon-MM, 8-bit): the Lite PCIe configuration space
  output reg  [20:0] hip_address,
  output reg         hip_read,
  output reg         hip_write,
  output reg  [7:0]  hip_writedata,
  input  wire [7:0]  hip_readdata,
  input  wire        hip_readdatavalid,
  input  wire        hip_waitrequest
);
  localparam [15:0] VID = 16'h1172;
  localparam [15:0] DID = 16'he0b0 + PORTID;
  localparam integer RAMDW = 4096;            // 16 KiB at BAR0 + 0
  localparam integer WINDOW = 800;            // cycles TLPBYPASS_ERR_EN[15] / [0] stay clear for the probes

  integer FAULT, FPORT;
  initial begin
    if (!$value$plusargs("RTILE_FAULT=%d", FAULT) && !$value$plusargs("PTILE_FAULT=%d", FAULT)) FAULT = 0;
    if (!$value$plusargs("RTILE_FAULT_PORT=%d", FPORT) && !$value$plusargs("PTILE_FAULT_PORT=%d", FPORT)) FPORT = 0;
    if (FPORT != PORTID) FAULT = 0;
  end

  assign rx_st_ready = 1'b1;
  wire rst = ~reset_status_n | ~link_up;

  integer hchecks, herrors;
  initial begin hchecks = 0; herrors = 0; end
  task automatic hchk(input ok, input [1023:0] what);
    begin
      hchecks = hchecks + 1;
      if (!ok) begin herrors = herrors + 1; $display("PCIE4: ***Error --- up_ref (port %0d): %0s", PORTID, what); end
    end
  endtask

  // ---------------------------------------------------------------- the device's state
  reg [31:0] bar0;
  reg [15:0] cmd;
  reg [7:0]  my_bus;
  reg        bus_known;
  reg [31:0] ram [0:RAMDW-1];
  reg [31:0] r_src_lo, r_src_hi, r_len, r_dst, r_wb_lo, r_wb_hi, r_irq_lo, r_irq_hi, r_irqd;
  reg        r_done;
  integer    ri;
  initial begin
    bar0 = 32'h0; cmd = 16'h0; my_bus = 8'h0; bus_known = 1'b0; r_done = 1'b0;
    r_src_lo = 0; r_src_hi = 0; r_len = 0; r_dst = 0; r_wb_lo = 0; r_wb_hi = 0; r_irq_lo = 0; r_irq_hi = 0; r_irqd = 0;
    for (ri = 0; ri < RAMDW; ri = ri + 1) ram[ri] = 32'h0;
  end

  // ---------------------------------------------------------------- RX: a FIFO of TLPs (header, payload up to 128 DWs)
  localparam integer QN = 16;
  reg [127:0] q_hdr [0:QN-1];
  reg [7:0]   q_n   [0:QN-1];
  reg [31:0]  q_dat [0:QN*128-1];
  reg [4:0]   q_wp, q_rp;
  reg [127:0] cur_hdr;
  reg [7:0]   cur_n;
  integer     nvalid, k;
  always @(posedge clk) begin
    if (rst) begin
      q_wp <= 5'd0; cur_n <= 8'd0;
    end else if (rx_st_valid) begin
      nvalid = rx_st_eop ? (SDW - rx_st_empty) : SDW;
      if (rx_st_sop) begin
        cur_hdr = rx_st_hdr;
        cur_n = 8'd0;
      end
      for (k = 0; k < SDW; k = k + 1)
        if (k < nvalid && (cur_n + k) < 128) q_dat[q_wp[3:0] * 128 + cur_n + k] <= rx_st_data[32*k +: 32];
      cur_n = cur_n + 8'(nvalid);
      if (rx_st_eop) begin
        q_hdr[q_wp[3:0]] <= cur_hdr;
        q_n[q_wp[3:0]] <= cur_n;
        q_wp <= q_wp + 5'd1;
        cur_n = 8'd0;
      end
    end
  end

  // ---------------------------------------------------------------- TX engine: one TLP at a time, slot by slot, valid only in ready cycles
  reg [127:0] txh;
  reg [31:0]  txd [0:255];
  integer     txn;
  reg         txgo;
  reg         txbusy;
  reg [2:0]   rdy_sh;
  reg         t_open;
  integer     t_ndw, t_slot, tn;
  reg [127:0] t_hdr;
  initial begin txgo = 1'b0; txbusy = 1'b0; t_open = 1'b0; tx_st_valid = 1'b0; tx_st_sop = 1'b0; tx_st_eop = 1'b0; tx_st_tlp_prfx = 32'h0; end
  always @(posedge clk) begin
    rdy_sh <= {rdy_sh[1:0], tx_st_ready};
    tx_st_valid <= 1'b0; tx_st_sop <= 1'b0; tx_st_eop <= 1'b0;
    if (rst) begin
      t_open <= 1'b0; txbusy <= 1'b0; rdy_sh <= 3'b0;
    end else begin
      if (!t_open) begin
        if (txgo && !txbusy) begin txbusy <= 1'b1; t_open <= 1'b1; t_hdr <= txh; t_ndw = txn; t_slot = 0; end
      end else if (rdy_sh[1]) begin
        tx_st_valid <= 1'b1; tx_st_sop <= (t_slot == 0); tx_st_hdr <= (t_slot == 0) ? t_hdr : 128'h0;
        for (tn = 0; tn < SDW; tn = tn + 1) tx_st_data[32*tn +: 32] <= (t_slot * SDW + tn < t_ndw) ? txd[t_slot * SDW + tn] : 32'h0;
        if ((t_slot + 1) * SDW >= t_ndw) begin tx_st_eop <= 1'b1; t_open <= 1'b0; txbusy <= 1'b0; end
        t_slot = t_slot + 1;
      end
    end
    if (txgo && txbusy) txgo <= 1'b0;
  end
  task automatic wait_clk(input integer n);
    integer q;
    begin for (q = 0; q < n; q = q + 1) @(posedge clk); end
  endtask
  task automatic post(input [127:0] h, input integer ndw);
    begin
      txh = h; txn = ndw;
      @(posedge clk); txgo = 1'b1;
      @(posedge clk);
      while (txgo) @(posedge clk);
      while (txbusy) @(posedge clk);
    end
  endtask

  // ---------------------------------------------------------------- TLP builders
  // a Completion: `ndw` payload DWs (0: no data), status, completer bus, byte count, requester ID / tag, lower address
  function [127:0] cpl_hdr(input integer ndw, input [2:0] status, input [11:0] bc, input [15:0] rid, input [7:0] tg, input [6:0] low);
    cpl_hdr = {(ndw == 0 ? 3'b000 : 3'b010), 5'b01010, 14'h0, ndw[9:0],
               my_bus, 8'h00, status, 1'b0, bc,
               rid, tg, 1'b0, low, 32'h0};
  endfunction
  function [127:0] mwr_hdr(input [63:0] a, input integer ndw);
    mwr_hdr = {(a >> 32 != 0 ? 3'b011 : 3'b010), 5'b00000, 14'h0, ndw[9:0],
               my_bus, 8'h00, 8'h00, (ndw == 1 ? 4'h0 : 4'hf), 4'hf,
               (a >> 32 != 0 ? a[63:32] : a[31:0]), (a >> 32 != 0 ? a[31:0] : 32'h0)};
  endfunction
  function [127:0] mrd_hdr(input [63:0] a, input integer ndw, input [7:0] tg);
    mrd_hdr = {(a >> 32 != 0 ? 3'b001 : 3'b000), 5'b00000, 14'h0, ndw[9:0],
               my_bus, 8'h00, tg, (ndw == 1 ? 4'h0 : 4'hf), 4'hf,
               (a >> 32 != 0 ? a[63:32] : a[31:0]), (a >> 32 != 0 ? a[31:0] : 32'h0)};
  endfunction

  // ---------------------------------------------------------------- Hard IP reconfiguration (Lite PCIe configuration space)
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
      hchk(hip_readdatavalid, "hip_reconfig_readdatavalid");
      @(posedge clk);
    end
  endtask
  // the registers of the Lite space (Tbl 45): PMCSR (regno 17), Link Capabilities / Control / Status (27, 28), AER (65..74), the store of the other capabilities (80..143)
  function is_lite(input integer r);
    is_lite = (r == 17) || (r == 27) || (r == 28) || (r >= 65 && r <= 74) || (r >= 80 && r <= 143);
  endfunction
  task automatic lite_rd32(input [20:0] a, output [31:0] d);
    reg [7:0] x0, x1, x2, x3;
    begin
      rc_read(a, x0); rc_read(a + 21'd1, x1); rc_read(a + 21'd2, x2); rc_read(a + 21'd3, x3);
      d = {x3, x2, x1, x0};
    end
  endtask
  // the write-back of the bytes a Configuration write wrote (first byte enables `be`)
  task automatic lite_wb(input integer r, input [3:0] be, input [31:0] d);
    integer kk;
    begin
      wait_clk(40);   // the Completion has left the IP (at least the guide's 8 cycles; the TX path of the model adds its ready latency and the ready stalls: the guide's way to see it, pX_tx_ehp_deallocate_empty_o "after the Completion enters the TX streaming interface", is not generated)
      for (kk = 0; kk < 4; kk = kk + 1) if (be[kk]) rc_write(21'({r[10:0], 2'b00}) + 21'(kk), d[8*kk +: 8]);
    end
  endtask
  reg f61_done, f60_done;
  initial begin f61_done = 1'b0; f60_done = 1'b0; end
  reg [7:0] b8;
  initial begin
    hip_read = 1'b0; hip_write = 1'b0; hip_address = 21'h0; hip_writedata = 8'h0;
    wait (!rst);
    wait_clk(60);
    rc_read(21'h0040, b8); hchk(b8 == 8'h01, "Lite space: Power Management capability ID is 01h");
    rc_read(21'h0042, b8); hchk(b8 == 8'h03, "Lite space: PM Capabilities version 3");
    rc_write(21'h0044, 8'h00); rc_read(21'h0044, b8); hchk(b8 == 8'h00, "Lite space: Power State D0 reads back");
    rc_read(LITE_ST + 21'd4, b8); hchk(b8 == 8'h01, "TLPBYPASS_ERR_EN [7:0] resets to 01h (Tbl 43)");
    rc_read(LITE_ST + 21'd5, b8); hchk(b8 == 8'hff, "TLPBYPASS_ERR_EN [15:8] resets to ffh");
    rc_read(LITE_ST + 21'd6, b8); hchk(b8 == 8'h0f, "TLPBYPASS_ERR_EN [23:16] resets to 0fh");
    rc_read(LITE_ST, b8); hchk(b8 == 8'h00, "TLPBYPASS_ERR_STATUS [7:0] resets to 0 (Tbl 44)");
    rc_read(LITE_ST + 21'd1, b8); hchk(b8 == 8'h00, "TLPBYPASS_ERR_STATUS [15:8] resets to 0");
    rc_write(LITE_ST, 8'hff); rc_read(LITE_ST, b8); hchk(b8 == 8'h00, "TLPBYPASS_ERR_STATUS write 1 to clear leaves 0");
    // the windows of the receive filter's probes (crates/ptile-carc/src/bpf.rs): the application clears TLPBYPASS_ERR_EN[15] (malformed TLP), then [0] (ECRC error), each for WINDOW cycles, in which
    // the link partner sends a malformed TLP / an ECRC error: neither TLPBYPASS_ERR_STATUS nor serr_out_o may report it
    rc_write(LITE_ST + 21'd5, 8'h7f); rc_read(LITE_ST + 21'd5, b8); hchk(b8 == 8'h7f, "TLPBYPASS_ERR_EN[15] is writable");
    wait_clk(WINDOW);
    rc_write(LITE_ST + 21'd5, 8'hff); rc_read(LITE_ST + 21'd5, b8); hchk(b8 == 8'hff, "TLPBYPASS_ERR_EN[15] is writable (restored)");
    rc_write(LITE_ST + 21'd4, 8'h00); rc_read(LITE_ST + 21'd4, b8); hchk(b8 == 8'h00, "TLPBYPASS_ERR_EN is writable");
    wait_clk(WINDOW);
    rc_write(LITE_ST + 21'd4, 8'h01); rc_read(LITE_ST + 21'd4, b8); hchk(b8 == 8'h01, "TLPBYPASS_ERR_EN is writable (restored)");
  end

  // ---------------------------------------------------------------- the device
  // TLP being handled
  reg [127:0] h;
  reg [7:0]   hn;
  reg [3:0]   h_idx;
  reg [2:0]   h_fmt;
  reg [4:0]   h_typ;
  reg [9:0]   h_len;
  reg [15:0]  h_rid;
  reg [7:0]   h_tag;
  reg [63:0]  h_addr;
  integer     ndw_i, rem, ch, off, base, ci, cfgs_seen, regno;
  reg [31:0]  v, wv;
  reg [6:0]   lo;
  reg [63:0]  a;
  reg [7:0]   dtag;
  integer     dma_off, got, chunk, nchunk, wrch;
  reg         cpl_swallowed;

  function [31:0] cfg_rd(input integer r);
    begin
      case (r)
        0:  cfg_rd = {DID, VID};
        1:  cfg_rd = {16'h0010, cmd};   // Status: capabilities list
        2:  cfg_rd = 32'h0580_0001;
        3:  cfg_rd = 32'h0000_0000;
        4:  cfg_rd = bar0 & 32'hffff_0000;
        11: cfg_rd = {16'h0001, VID};
        13: cfg_rd = 32'h0000_0040;     // Capabilities Pointer: the Power Management capability
        16: cfg_rd = 32'h0003_6001;     // Power Management capability: ID 01h, next 60h, version 3
        24: cfg_rd = 32'h0052_0010;     // PCI Express capability: ID 10h, last, version 2, Upstream Port of a switch
        64: cfg_rd = 32'h0002_0001;     // AER extended capability header: ID 0001h, version 2, last
        default: cfg_rd = 32'h0;
      endcase
    end
  endfunction

  // the register read of BAR0 + off (off >= 0xF000)
  function [31:0] reg_rd(input integer o);
    begin
      case (o)
        32'hF000: reg_rd = r_src_lo;
        32'hF004: reg_rd = r_src_hi;
        32'hF008: reg_rd = r_len;
        32'hF00C: reg_rd = r_dst;
        32'hF010: reg_rd = r_wb_lo;
        32'hF014: reg_rd = r_wb_hi;
        32'hF01C: reg_rd = {31'h0, r_done};
        32'hF020: reg_rd = r_irq_lo;
        32'hF024: reg_rd = r_irq_hi;
        32'hF028: reg_rd = r_irqd;
        32'hF030: reg_rd = {16'(herrors), 16'(hchecks)};
        default: reg_rd = 32'h0;
      endcase
    end
  endfunction

  // pop the TLP at the head of the FIFO into h / hn / h_idx
  task automatic pop;
    begin
      h_idx = q_rp[3:0]; h = q_hdr[h_idx]; hn = q_n[h_idx];
      q_rp <= q_rp + 5'd1; @(posedge clk);
    end
  endtask

  // the DMA: read the host's memory, store it, write it back, interrupt
  task automatic dma;
    integer rr;
    begin
      dma_off = 0; r_done <= 1'b0;
      while (dma_off < r_len) begin
        chunk = (r_len - dma_off > 512) ? 512 : (r_len - dma_off);
        dtag = dtag + 8'd1;
        a = {r_src_hi, r_src_lo} + dma_off;
        post(mrd_hdr(a, chunk / 4, dtag), 0);
        got = 0;
        // the completions of the read: reassembled by tag (Completions of one request arrive in order)
        while (got < chunk / 4) begin
          while (q_rp == q_wp) @(posedge clk);
          pop;
          if (h[124:120] == 5'b01010 && h[47:40] == dtag) begin
            for (rr = 0; rr < hn && rr < 128; rr = rr + 1) ram[(r_dst + dma_off) / 4 + got + rr] = q_dat[h_idx * 128 + rr];
            got = got + hn;
          end
        end
        dma_off = dma_off + chunk;
      end
      // write it back, at most 128 bytes per write (Max Payload Size 128 bytes: no PCI Express capability here, the default)
      dma_off = 0;
      while (dma_off < r_len) begin
        wrch = (r_len - dma_off > 128) ? 128 : (r_len - dma_off);
        for (rr = 0; rr < wrch / 4; rr = rr + 1) txd[rr] = ram[(r_dst + dma_off) / 4 + rr];
        a = {r_wb_hi, r_wb_lo} + dma_off;
        post(mwr_hdr(a, wrch / 4), wrch / 4);
        dma_off = dma_off + wrch;
      end
      // the interrupt: a memory write of the data to the address
      txd[0] = r_irqd;
      post(mwr_hdr({r_irq_hi, r_irq_lo}, 1), 1);
      r_done <= 1'b1;
    end
  endtask

  initial begin
    dtag = 8'h40; cfgs_seen = 0; q_rp = 5'd0; cpl_swallowed = 1'b0;
    wait (!rst);
    forever begin
      while (q_rp == q_wp) @(posedge clk);
      pop;
      h_fmt = h[127:125]; h_typ = h[124:120]; h_len = h[105:96]; h_rid = h[95:80]; h_tag = h[79:72];
      h_addr = h_fmt[0] ? {h[63:32], h[31:0]} : {32'h0, h[63:32]};
      if (h_typ == 5'b00100 || h_typ == 5'b00101) begin
        // ---- a configuration request: Type 0 is ours, Type 1 is not for an endpoint (Unsupported Request)
        if (!bus_known && h_typ == 5'b00100) begin my_bus = h[63:56]; bus_known = 1'b1; end
        regno = int'({h[43:40], h[39:34]});
        if (h_typ == 5'b00101) begin
          post(cpl_hdr(0, 3'b001, 12'd4, h_rid, h_tag, 7'h0), 0);
        end else if (!h_fmt[1]) begin
          if (is_lite(regno)) lite_rd32(21'({regno[10:0], 2'b00}), txd[0]);   // a register of the Lite space is read through hip_reconfig
          else txd[0] = cfg_rd(regno);
          post(cpl_hdr(1, 3'b000, 12'd4, h_rid, h_tag, 7'h0), 1);
        end else begin
          wv = q_dat[h_idx * 128];
          if (regno == 1) begin
            if (h[64]) cmd[7:0] = wv[7:0] & 8'h46;           // the writable bits: memory space, bus master, parity error response
            if (h[65]) cmd[15:8] = wv[15:8] & 8'h07;
          end
          if (regno == 4) bar0 = wv;
          cfgs_seen = cfgs_seen + 1;
          if (is_lite(regno) && FAULT == 62 && regno == 17) lite_wb(regno, h[67:64], wv);   // fault 62: the Power State is written back BEFORE the Completion (RT-BP-09)
          if (FAULT == 60 && h_tag < 8'hF0 && !f60_done) begin
            // fault 60: the first configuration write of the root complex (not one of the probes, tags 0xF0 and above) is never completed (RT-BP-01)
            f60_done = 1'b1;
          end else begin
            post(cpl_hdr(0, 3'b000, 12'd4, h_rid, h_tag, 7'h0), 0);
          end
          // the write-back (Tbl 45), after the Completion; fault 61: the first write to the Power Management Control register is never written back (RT-BP-08)
          if (is_lite(regno) && FAULT != 62 && !(FAULT == 61 && regno == 17 && !f61_done)) lite_wb(regno, h[67:64], wv);
          if (FAULT == 61 && regno == 17) f61_done = 1'b1;
        end
      end else if (h_typ == 5'b00000 && h_fmt[1]) begin
        // ---- memory write
        if (cmd[1] && h_addr[31:16] == bar0[31:16]) begin
          off = int'(h_addr[15:0]);
          for (ci = 0; ci < hn; ci = ci + 1) begin
            wv = q_dat[h_idx * 128 + ci];
            if (off + 4 * ci < RAMDW * 4) ram[(off + 4 * ci) / 4] = wv;
            else case (off + 4 * ci)
              32'hF000: r_src_lo = wv;  32'hF004: r_src_hi = wv;  32'hF008: r_len = wv;     32'hF00C: r_dst = wv;
              32'hF010: r_wb_lo = wv;   32'hF014: r_wb_hi = wv;   32'hF020: r_irq_lo = wv;  32'hF024: r_irq_hi = wv;
              32'hF028: r_irqd = wv;
              32'hF018: if (wv[0]) dma;
              default: ;
            endcase
          end
        end
      end else if (h_typ == 5'b00000) begin
        // ---- memory read: completions split at 64-byte boundaries
        ndw_i = (h_len == 10'd0) ? 1024 : int'(h_len);
        if (cmd[1] && h_addr[31:16] == bar0[31:16]) begin
          rem = ndw_i * 4; a = h_addr;
          while (rem > 0) begin
            lo = a[6:0];
            ch = 64 - lo[5:0]; if (ch > rem) ch = rem;
            off = int'(a[15:0]);
            for (ci = 0; ci < ch / 4; ci = ci + 1) txd[ci] = (off + 4 * ci < RAMDW * 4) ? ram[(off + 4 * ci) / 4] : reg_rd(off + 4 * ci);
            post(cpl_hdr(ch / 4, 3'b000, (rem == 4096) ? 12'd0 : rem[11:0], h_rid, h_tag, lo), ch / 4);
            a = a + ch; rem = rem - ch;
          end
        end else begin
          post(cpl_hdr(0, 3'b001, 12'd4, h_rid, h_tag, 7'h0), 0);   // Unsupported Request
        end
      end
      // anything else (messages, stray completions) is dropped
    end
  end
endmodule
