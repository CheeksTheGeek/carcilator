// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: ultraembedded/core_ddr3_controller (ddr3_axi: an AXI-4 DDR3 controller with a DFI interface, DLL-off, CL 6, CWL 6, DDR_MHZ = 100) driving our
// DDR3 SDRAM component model (crates/ddr3-carc: x16, 2 Gb, DLL-off clock, timing checker) through oss_ddr3_phy (the behavioural stand-in of the design's Xilinx
// 7-series PHY, see its header). The bench is an AXI-4 master with a shadow memory: INCR bursts of 1, 2, 4, 8 or 16 beats aligned to their size (all the design supports) with random byte strobes to 16 pages spread over
// all eight banks, then every written word is read back (single and burst reads, interleaved with new writes) and compared. The device model's timing and
// protocol checker prints a `DDR3 VIOLATION` line for every rule the controller breaks.
// Output: "UE-DDR3: PASS (<n> words checked)" / "UE-DDR3: FAIL ...", the model's "DDR3 VIOLATIONS: <n>" at the end.
`timescale 1ps/1ps

module tb;
  parameter int NOPS = 1500;
  parameter int SEED = 7;
  parameter longint WATCH_US = 80000;
  parameter int TCK_PS = 10000;

  logic clk = 1'b0;
  always #(TCK_PS / 2) clk = ~clk;
  logic rst = 1'b1;
  initial begin
    #250000000;          // 250 us: RESET_n low long enough (>= 200 us) before the controller's own 600 us start delay
    @(posedge clk); rst <= 1'b0;
  end

  // AXI4 master side
  logic awvalid = 0, wvalid = 0, wlast = 0, bready = 1, arvalid = 0, rready = 1;
  logic [31:0] awaddr = 0, wdata = 0, araddr = 0; logic [3:0] wstrb = 0, awid = 0, arid = 0; logic [7:0] awlen = 0, arlen = 0; logic [1:0] awburst = 2'b01, arburst = 2'b01;
  wire awready, wready, bvalid, arready, rvalid, rlast; wire [1:0] bresp, rresp; wire [3:0] bid, rid; wire [31:0] rdata;
  wire [31:0] dfi_rddata; wire dfi_rddata_valid; wire [1:0] dfi_rddata_dnv;
  wire [14:0] dfi_address; wire [2:0] dfi_bank; wire dfi_cas_n, dfi_cke, dfi_cs_n, dfi_odt, dfi_ras_n, dfi_reset_n, dfi_we_n, dfi_wrdata_en, dfi_rddata_en;
  wire [31:0] dfi_wrdata; wire [3:0] dfi_wrdata_mask;

  ddr3_axi #(.DDR_MHZ(1000000 / TCK_PS), .DDR_WRITE_LATENCY(4), .DDR_READ_LATENCY(4)) dut (
    .clk_i(clk), .rst_i(rst),
    .inport_awvalid_i(awvalid), .inport_awaddr_i(awaddr), .inport_awid_i(awid), .inport_awlen_i(awlen), .inport_awburst_i(awburst),
    .inport_wvalid_i(wvalid), .inport_wdata_i(wdata), .inport_wstrb_i(wstrb), .inport_wlast_i(wlast), .inport_bready_i(bready),
    .inport_arvalid_i(arvalid), .inport_araddr_i(araddr), .inport_arid_i(arid), .inport_arlen_i(arlen), .inport_arburst_i(arburst), .inport_rready_i(rready),
    .dfi_rddata_i(dfi_rddata), .dfi_rddata_valid_i(dfi_rddata_valid), .dfi_rddata_dnv_i(dfi_rddata_dnv),
    .inport_awready_o(awready), .inport_wready_o(wready), .inport_bvalid_o(bvalid), .inport_bresp_o(bresp), .inport_bid_o(bid),
    .inport_arready_o(arready), .inport_rvalid_o(rvalid), .inport_rdata_o(rdata), .inport_rresp_o(rresp), .inport_rid_o(rid), .inport_rlast_o(rlast),
    .dfi_address_o(dfi_address), .dfi_bank_o(dfi_bank), .dfi_cas_n_o(dfi_cas_n), .dfi_cke_o(dfi_cke), .dfi_cs_n_o(dfi_cs_n), .dfi_odt_o(dfi_odt),
    .dfi_ras_n_o(dfi_ras_n), .dfi_reset_n_o(dfi_reset_n), .dfi_we_n_o(dfi_we_n), .dfi_wrdata_o(dfi_wrdata), .dfi_wrdata_en_o(dfi_wrdata_en),
    .dfi_wrdata_mask_o(dfi_wrdata_mask), .dfi_rddata_en_o(dfi_rddata_en));

  wire ck_p, ck_n, cke, reset_n, ras_n, cas_n, we_n, cs_n, odt; wire [2:0] ba; wire [13:0] addr; wire [1:0] dm;
  wire [1:0] dqs_p, dqs_n; wire [15:0] dq;
  oss_ddr3_phy #(.TCK_PS(TCK_PS), .TPHY_RDLAT(4)) phy (
    .clk_i(clk), .rst_i(rst), .dfi_address_i(dfi_address), .dfi_bank_i(dfi_bank), .dfi_cas_n_i(dfi_cas_n), .dfi_cke_i(dfi_cke), .dfi_cs_n_i(dfi_cs_n),
    .dfi_odt_i(dfi_odt), .dfi_ras_n_i(dfi_ras_n), .dfi_reset_n_i(dfi_reset_n), .dfi_we_n_i(dfi_we_n), .dfi_wrdata_i(dfi_wrdata), .dfi_wrdata_en_i(dfi_wrdata_en),
    .dfi_wrdata_mask_i(dfi_wrdata_mask), .dfi_rddata_en_i(dfi_rddata_en), .dfi_rddata_o(dfi_rddata), .dfi_rddata_valid_o(dfi_rddata_valid),
    .dfi_rddata_dnv_o(dfi_rddata_dnv), .ddr3_ck_p_o(ck_p), .ddr3_ck_n_o(ck_n), .ddr3_cke_o(cke), .ddr3_reset_n_o(reset_n), .ddr3_ras_n_o(ras_n),
    .ddr3_cas_n_o(cas_n), .ddr3_we_n_o(we_n), .ddr3_cs_n_o(cs_n), .ddr3_ba_o(ba), .ddr3_addr_o(addr), .ddr3_odt_o(odt), .ddr3_dm_o(dm),
    .ddr3_dqs_p_io(dqs_p), .ddr3_dqs_n_io(dqs_n), .ddr3_dq_io(dq));

  // the device: x16 2 Gb DDR3, clock inside the DLL-off range (tCK >= 8 ns)
  ddr3_comp #(.GRADE("DDR3-800E"), .TCK_PS(TCK_PS), .tDQSCK_PS(0)) mem (
    .CK(ck_p), .CK_n(ck_n), .CKE(cke), .CS_n(cs_n), .RAS_n(ras_n), .CAS_n(cas_n), .WE_n(we_n), .ODT(odt), .RESET_n(reset_n), .BA(ba), .A({2'b00, addr}),
    .DQ(dq), .DQSL(dqs_p[0]), .DQSL_n(dqs_n[0]), .DQSU(dqs_p[1]), .DQSU_n(dqs_n[1]), .DML(dm[0]), .DMU(dm[1]), .ODT_STATE());

  // ---- AXI driver and shadow memory: 16 pages of 4 KiB, one per bank group of rows, shadow word + valid byte lanes
  localparam int NPAGES = 16;
  localparam int PW = 512;               // words per page: one 2 KB row (the controller's column field is address bits 10:2)
  logic [31:0] sh [0:NPAGES*PW-1];
  logic [3:0] shv [0:NPAGES*PW-1];
  function automatic [31:0] page_base(input integer p);
    // page p: bank = p % 8 (the controller's RBC mapping: column = address bits 10:0, bank = 13:11, row = 28:14), row = 3 * (p / 8) + 1 + p % 3
    page_base = ((((3 * (p / 8) + 1 + p % 3) << 3) | (p % 8)) << 11);
  endfunction
  integer errors = 0, words_checked = 0, nreads = 0, nwrites = 0, cur_op = 0;
  string where = "init";
  integer seed = SEED;
  function automatic integer rnd(input integer n);
    seed = seed * 1103515245 + 12345;
    rnd = ((seed >>> 8) & 32'h7fffff) % n;
  endfunction

  // write responses are counted by a monitor (a one-clock bvalid can be missed by a task that is between two clock edges)
  integer nb_seen = 0;
  logic [1:0] last_bresp = 2'b00;
  always @(posedge clk) if (bvalid && bready) begin nb_seen <= nb_seen + 1; last_bresp <= bresp; end

  task automatic axi_write(input integer page, input integer w0, input integer len);   // len beats (1..16)
    logic [31:0] a;
    integer i, n, nb0;
    nb0 = nb_seen;
    a = page_base(page) + 4 * w0;
    @(posedge clk); #1; awvalid = 1; awaddr = a; awlen = len - 1; awid = 4'd1; awburst = 2'b01;
    @(posedge clk); while (!awready) @(posedge clk);
    #1; awvalid = 0;
    for (i = 0; i < len; i++) begin
      logic [31:0] d; logic [3:0] st;
      d = {16'(rnd(65536)), 16'(rnd(65536))}; st = (rnd(4) == 0) ? 4'(rnd(15) + 1) : 4'hf;
      #1; wvalid = 1; wdata = d; wstrb = st; wlast = (i == len - 1);
      @(posedge clk); while (!wready) @(posedge clk);
      for (int b = 0; b < 4; b++) if (st[b]) begin sh[page * PW + w0 + i][8*b +: 8] = d[8*b +: 8]; shv[page * PW + w0 + i][b] = 1'b1; end
    end
    #1; wvalid = 0; wlast = 0;
    while (nb_seen == nb0) @(posedge clk);
    @(posedge clk);
    if (last_bresp !== 2'b00) begin errors++; $display("UE-DDR3: FAIL write response %b", last_bresp); end
    nwrites++;
  endtask

  task automatic axi_read_check(input integer page, input integer w0, input integer len);
    logic [31:0] a;
    integer i;
    a = page_base(page) + 4 * w0;
    @(posedge clk); #1; arvalid = 1; araddr = a; arlen = len - 1; arid = 4'd2; arburst = 2'b01;
    @(posedge clk); while (!arready) @(posedge clk);
    #1; arvalid = 0;
    i = 0;
    while (i < len) begin
      @(posedge clk);
      if (rvalid && rready) begin
        for (int b = 0; b < 4; b++) if (shv[page * PW + w0 + i][b]) begin
          words_checked++;
          if (rdata[8*b +: 8] !== sh[page * PW + w0 + i][8*b +: 8]) begin
            errors++;
            if (errors <= 8) $display("UE-DDR3: FAIL page %0d word %0d byte %0d read %h want %h", page, w0 + i, b, rdata[8*b +: 8], sh[page * PW + w0 + i][8*b +: 8]);
          end
        end
        if (rlast !== (i == len - 1)) begin errors++; $display("UE-DDR3: FAIL rlast at beat %0d of %0d", i, len); end
        i++;
      end
    end
    nreads++;
  endtask

  initial begin
    for (int i = 0; i < NPAGES * PW; i++) begin sh[i] = 32'd0; shv[i] = 4'd0; end
    wait (!rst);
    repeat (70000) @(posedge clk);       // the controller's 600 us start delay and its initialisation
    for (int op = 0; op < NOPS; op++) begin
      int pg, w0, len;
      cur_op = op; where = "random ops";
      pg = rnd(NPAGES); len = 1 << rnd(5); w0 = rnd(PW / len) * len;   // the design supports bursts of 1, 2, 4, 8, 16 beats aligned to their size only (ddr3_axi_pmem.v assertions)
      case (rnd(3))
        0: begin axi_write(pg, w0, len); axi_read_check(pg, w0, len); end
        1: axi_write(pg, w0, len);
        default: axi_read_check(pg, w0, len);   // reads of what was written before (unwritten bytes are not compared)
      endcase
    end
    where = "final sweep";
    // final sweep: read every page back in bursts of 16
    for (int pg = 0; pg < NPAGES; pg++) for (int w0 = 0; w0 < PW; w0 += 16) axi_read_check(pg, w0, 16);
    repeat (200) @(posedge clk);
    begin   // +IDLE_US=<n>: keep the clock and the controller's refresh running for n us after the traffic (the refresh interval drift of docs/ref/oss-ue-ddr3.md shows only after ~22 ms)
      longint idle_us;
      if ($value$plusargs("IDLE_US=%d", idle_us)) #(idle_us * 64'd1000000);
    end
    if (errors == 0) $display("UE-DDR3: PASS (%0d bytes checked, %0d bursts written, %0d read)", words_checked, nwrites, nreads);
    else $display("UE-DDR3: FAIL (%0d errors)", errors);
    $finish;
  end

  // ---- diagnostics: +TR_FROM_US=<n> +TR_TO_US=<m> prints, at every clock where one of them changes, the controller's state machine, its request / accept / id-FIFO handshake,
  // the DFI command pins and the read data valid (used to root-cause docs/ref/oss-ue-ddr3.md); off by default
  longint tr_from = -1, tr_to = -1;
  initial begin
    if ($value$plusargs("TR_FROM_US=%d", tr_from) && !$value$plusargs("TR_TO_US=%d", tr_to)) tr_to = tr_from + 20;
  end
  logic [63:0] tr_prev = 64'd0;
  always @(posedge clk) if (tr_from >= 0 && $time >= tr_from * 1000000 && $time <= tr_to * 1000000) begin
    logic [63:0] cur;
    cur = {dut.u_core.state_q, dut.u_core.target_state_q, dut.u_core.refresh_q, dut.u_core.cmd_accept_w, dut.u_core.ram_req_w, dut.u_core.ram_rd_w, dut.u_core.id_fifo_space_w,
           dut.u_core.ram_accept_w, dut.u_core.ram_ack_w, dfi_cs_n, dfi_ras_n, dfi_cas_n, dfi_we_n, dfi_rddata_en, dfi_rddata_valid, dfi_wrdata_en,
           dut.u_core.u_id_fifo.count};
    if (cur !== tr_prev) begin
      $display("UE-TRACE t=%0t state=%0d tgt=%0d refresh=%b cmd_accept=%b req=%b rd=%b idspace=%b idcnt=%0d accept=%b ack=%b cmd=%b%b%b%b delay=%0d rden=%b rdvalid=%b wren=%b",
               $time, dut.u_core.state_q, dut.u_core.target_state_q, dut.u_core.refresh_q, dut.u_core.cmd_accept_w, dut.u_core.ram_req_w, dut.u_core.ram_rd_w, dut.u_core.id_fifo_space_w,
               dut.u_core.u_id_fifo.count, dut.u_core.ram_accept_w, dut.u_core.ram_ack_w, dfi_cs_n, dfi_ras_n, dfi_cas_n, dfi_we_n, dut.u_core.u_seq.delay_q, dfi_rddata_en, dfi_rddata_valid, dfi_wrdata_en);
      tr_prev = cur;
    end
  end
  logic [7:0] tra_prev = 8'd0;
  always @(posedge clk) if (tr_from >= 0 && $time >= tr_from * 1000000 && $time <= tr_to * 1000000) begin
    if ({arvalid, arready, awvalid, awready, wvalid, wready, bvalid, rvalid} !== tra_prev) begin
      $display("UE-TRACE-AXI t=%0t arvalid=%b arready=%b awvalid=%b awready=%b wvalid=%b wready=%b bvalid=%b rvalid=%b core: rd=%b wr=%h addr=%h", $time, arvalid, arready, awvalid, awready,
               wvalid, wready, bvalid, rvalid, dut.u_core.ram_rd_w, dut.u_core.ram_wr_w, dut.u_core.ram_addr_w);
      tra_prev = {arvalid, arready, awvalid, awready, wvalid, wready, bvalid, rvalid};
    end
  end
  initial begin
    #(WATCH_US * 64'd1000000);
    $display("UE-DDR3: FAIL watchdog (%0d us) in %s op %0d: awvalid=%b awready=%b wvalid=%b wready=%b bvalid=%b arvalid=%b arready=%b rvalid=%b nwrites=%0d nreads=%0d", WATCH_US, where, cur_op,
             awvalid, awready, wvalid, wready, bvalid, arvalid, arready, rvalid, nwrites, nreads);
    $finish;
  end
endmodule
