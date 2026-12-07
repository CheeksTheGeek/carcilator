// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the DDR5 memory controller core (crates/ddr5-mc, foreign module ddr5_mc_core.sv) on the DFI 6.0.1 PHY module (dfi_phy.sv: PHY + DDR5 device
// model + DFI checker + device checker), under Carcilator. Everything here is independent of the Rust models:
//   * a seeded request generator (xorshift64 written in this file) over the whole bank / bank group space, a few rows per bank so that row hits and
//     conflicts both happen, reads only of addresses written earlier in submission order;
//   * a scoreboard: an associative array holding the last data written to every address; at the controller's ack the expected data of a read is the array
//     content at that point (same-bank requests are served in order, so this is what a correct read returns); every response must carry a known id of the
//     right direction exactly once, and every read must return exactly the expected data (masked to the device width);
//   * completion and liveness: every request is answered, nothing is left outstanding, init completes, and a clock limit fails the run.
// The DFI checker and the device checker inside dfi_phy report at the end (DFI VIOLATIONS / DFI DEVICE VIOLATIONS, DFIPHY RULE-COUNT, DFIPHY DEVICE-RULE-COUNT).
// Plusargs: +SEED +NOPS +WRPCT +ROWS +COLS +ONLYBG(-1 = all) +GAP(clocks after each accepted request) +PHYUPD(clocks between PHY update requests, 0 = none)
//           +MAXCLK +MCFAULT=... (the core, see ddr5_mc_core.sv).
`timescale 1ps/1ps
module tb;
`include "dfi_params.svh"
  localparam int REFSB = P_REFSB;
  localparam int DENSITY = P_DENSITY;

  logic clk = 0;
  always #(P_TCK_PS) clk = ~clk;

  // ---- wires between the controller core and the PHY module
  wire init_start, ctrlupd_req, phyupd_ack, lp_ctrl_req, lp_data_req;
  wire [2:0] cmd_ratio, data_ratio;
  wire [4:0] lp_ctrl_wakeup, lp_data_wakeup;
  wire [7:0] cs, wrdata_cs, rddata_cs, wck_cs, wck_toggle;
  wire [55:0] cmdaddr;
  wire [3:0] wrdata_en, rddata_en, wck_en;
  wire [127:0] wrdata;
  wire init_complete, ctrlupd_ack, phyupd_req, lp_ctrl_ack, lp_data_ack;
  wire [3:0] rddata_valid;
  wire [127:0] rddata;
  logic phyupd_go = 0;

  // ---- user side
  logic req_valid = 0, req_write = 0;
  logic [2:0] req_bg = 0;
  logic [1:0] req_ba = 0;
  logic [17:0] req_row = 0;
  logic [10:0] req_col = 0;
  logic [15:0] req_id = 0;
  logic [255:0] req_wdata = 0;
  wire req_ack, req_nak, rsp_valid, rsp_write, mc_init_done;
  wire [15:0] rsp_id;
  wire [255:0] rsp_rdata;

  ddr5_mc_core #(.WIDTH(P_DQ_BITS), .DENSITY_GB(DENSITY), .GRADE(P_GRADE), .BIN(P_BIN), .DW(32), .REFSB(REFSB)) mc (
    .clk(clk), .dfi_init_start(init_start), .dfi_cmd_freq_ratio(cmd_ratio), .dfi_data_freq_ratio(data_ratio),
    .dfi_cs(cs), .dfi_cmdaddr(cmdaddr), .dfi_wrdata_en(wrdata_en), .dfi_wrdata_cs(wrdata_cs), .dfi_rddata_en(rddata_en), .dfi_rddata_cs(rddata_cs),
    .dfi_wck_en(wck_en), .dfi_wck_cs(wck_cs), .dfi_wck_toggle(wck_toggle), .dfi_wrdata(wrdata),
    .dfi_ctrlupd_req(ctrlupd_req), .dfi_phyupd_ack(phyupd_ack), .dfi_lp_ctrl_req(lp_ctrl_req), .dfi_lp_ctrl_wakeup(lp_ctrl_wakeup),
    .dfi_lp_data_req(lp_data_req), .dfi_lp_data_wakeup(lp_data_wakeup),
    .dfi_init_complete(init_complete), .dfi_rddata_valid(rddata_valid), .dfi_rddata(rddata), .dfi_ctrlupd_ack(ctrlupd_ack),
    .dfi_phyupd_req(phyupd_req), .dfi_lp_ctrl_ack(lp_ctrl_ack), .dfi_lp_data_ack(lp_data_ack),
    .req_valid(req_valid), .req_write(req_write), .req_bg(req_bg), .req_ba(req_ba), .req_row(req_row), .req_col(req_col), .req_id(req_id),
    .req_wdata(req_wdata), .req_ack(req_ack), .req_nak(req_nak), .rsp_valid(rsp_valid), .rsp_write(rsp_write), .rsp_id(rsp_id),
    .rsp_rdata(rsp_rdata), .mc_init_done(mc_init_done));

  dfi_phy #(.MEM(0), .WIDTH(P_DQ_BITS), .DENSITY_GB(DENSITY), .GRADE(P_GRADE), .BIN(P_BIN), .DW(32)) phy (
    .clk(clk), .dfi_init_start(init_start), .dfi_cmd_freq_ratio(cmd_ratio), .dfi_data_freq_ratio(data_ratio),
    .dfi_cs(cs), .dfi_cmdaddr(cmdaddr), .dfi_wrdata_en(wrdata_en), .dfi_wrdata_cs(wrdata_cs), .dfi_rddata_en(rddata_en), .dfi_rddata_cs(rddata_cs),
    .dfi_wck_en(wck_en), .dfi_wck_cs(wck_cs), .dfi_wck_toggle(wck_toggle), .dfi_wrdata(wrdata),
    .dfi_ctrlupd_req(ctrlupd_req), .dfi_phyupd_ack(phyupd_ack), .dfi_lp_ctrl_req(lp_ctrl_req), .dfi_lp_ctrl_wakeup(lp_ctrl_wakeup),
    .dfi_lp_data_req(lp_data_req), .dfi_lp_data_wakeup(lp_data_wakeup), .x_phyupd_go(phyupd_go),
    .dfi_init_complete(init_complete), .dfi_rddata_valid(rddata_valid), .dfi_rddata(rddata), .dfi_ctrlupd_ack(ctrlupd_ack),
    .dfi_phyupd_req(phyupd_req), .dfi_lp_ctrl_ack(lp_ctrl_ack), .dfi_lp_data_ack(lp_data_ack));

  // ---- configuration (plusargs)
  int seed = 1, nops = 400, wrpct = 45, rows = 3, cols = 4, onlybg = -1, gap = 0, phyupd = 3000;
  longint maxclk = 40000000;
  initial begin
    int v;
    if ($value$plusargs("SEED=%d", v)) seed = v;
    if ($value$plusargs("NOPS=%d", v)) nops = v;
    if ($value$plusargs("WRPCT=%d", v)) wrpct = v;
    if ($value$plusargs("ROWS=%d", v)) rows = v;
    if ($value$plusargs("COLS=%d", v)) cols = v;
    if ($value$plusargs("ONLYBG=%d", v)) onlybg = v;
    if ($value$plusargs("GAP=%d", v)) gap = v;
    if ($value$plusargs("PHYUPD=%d", v)) phyupd = v;
    if ($value$plusargs("MAXCLK=%d", v)) maxclk = v;
  end

  // ---- generator state
  localparam logic [15:0] DMASK = (P_DQ_BITS == 16) ? 16'hffff : (P_DQ_BITS == 8) ? 16'h00ff : 16'h000f;
  localparam int BANKS = 4;
  logic [63:0] rs = 64'h9e3779b97f4a7c15;
  logic started = 0;
  function automatic logic [63:0] xs(input logic [63:0] x);
    logic [63:0] y;
    y = x;
    y = y ^ (y << 13);
    y = y ^ (y >> 7);
    y = y ^ (y << 17);
    return y;
  endfunction
  task automatic rnd(output int unsigned v);
    rs = xs(rs);
    v = rs[47:16];
  endtask

  // scoreboard: last data written per address; for each outstanding request its direction and expected data
  logic [255:0] mem [logic [33:0]];
  logic [33:0] keys [$];
  logic [255:0] exp_data [int];
  bit exp_write [int];
  int sent = 0, completed = 0, reads = 0, writes = 0, errors = 0, outstanding = 0, naks = 0;
  logic [33:0] pend_key;
  logic pend_have = 0;
  typedef enum int {S_INIT, S_GEN, S_WAIT1, S_WAIT2, S_DRAIN, S_DONE} st_t;
  st_t st = S_INIT;
  int gapcnt = 0, drain = 0, nextid = 1, phycnt = 0;
  longint clks = 0;
  logic [255:0] pend_data;
  logic pend_write;
  logic [2:0] pend_bg;
  logic [1:0] pend_ba;
  logic [17:0] pend_row;
  logic [10:0] pend_col;
  int pend_id;
  int bgs;
  initial bgs = P_BGS;

  task automatic make_request;
    int unsigned a, b, c, d, e;
    logic [255:0] dat;
    int tries;
    logic [33:0] k;
    rnd(a);
    pend_id = nextid;
    nextid = nextid + 1;
    pend_write = (keys.size() == 0) || (int'(a % 100) < wrpct);
    if (pend_write) begin
      rnd(b); rnd(c); rnd(d); rnd(e);
      pend_bg = (onlybg >= 0) ? 3'(onlybg) : 3'(b % bgs);
      pend_ba = 2'(c % BANKS);
      pend_row = 18'((d % rows) * 977 + 5);
      pend_col = 11'((e % cols) * 16);
      dat = '0;
      for (int i = 0; i < 16; i++) begin
        rnd(a);
        dat[16*i +: 16] = a[15:0] & DMASK;
      end
      pend_data = dat;
      pend_key = {pend_bg, pend_ba, pend_row, pend_col};
    end else begin
      tries = 0;
      do begin
        rnd(b);
        k = keys[b % keys.size()];
        tries++;
      end while (onlybg >= 0 && int'(k[33:31]) != onlybg && tries < 100000);
      pend_key = k;
      pend_bg = k[33:31];
      pend_ba = k[30:29];
      pend_row = k[28:11];
      pend_col = k[10:0];
      pend_data = '0;
    end
    pend_have = 1;
  endtask

  // ---- the testbench machine
  always @(posedge clk) begin
    clks = clks + 1;
    if (clks > maxclk) begin
      $display("DDR5MC TIMEOUT after %0d clocks: sent %0d completed %0d outstanding %0d", clks, sent, completed, outstanding);
      $display("DDR5MC-E2E: FAIL (timeout)");
      $finish;
    end
    // the answer to the request of two clocks ago is registered BEFORE the response monitor: a write response can come in the same clock as its ack
    if (st == S_WAIT2) begin
        if (req_ack === 1'b1) begin
          if (pend_write) begin
            if (!mem.exists(pend_key)) keys.push_back(pend_key);
            mem[pend_key] = pend_data;
            exp_data[pend_id] = '0;
            exp_write[pend_id] = 1;
            writes = writes + 1;
          end else begin
            exp_data[pend_id] = mem[pend_key];
            exp_write[pend_id] = 0;
            reads = reads + 1;
          end
          outstanding = outstanding + 1;
          sent = sent + 1;
          pend_have = 0;
          gapcnt = gap;
          st <= S_GEN;
        end else if (req_nak === 1'b1) begin
          naks = naks + 1;
          st <= S_GEN;   // the same request again
        end else begin
          errors = errors + 1;
          $display("DDR5MC SB ERROR: neither ack nor nak for request %0d", pend_id);
          st <= S_GEN;
        end
    end
    // response monitor: every response is of a known outstanding request of its direction; a read returns exactly the scoreboard's data
    if (rsp_valid) begin
      if (!exp_data.exists(int'(rsp_id))) begin
        errors = errors + 1;
        $display("DDR5MC SB ERROR: response with unknown or repeated id %0d", rsp_id);
      end else begin
        if (exp_write[int'(rsp_id)] != rsp_write) begin
          errors = errors + 1;
          $display("DDR5MC SB ERROR: id %0d direction mismatch (request write=%0d, response write=%0d)", rsp_id, exp_write[int'(rsp_id)], rsp_write);
        end else if (!rsp_write && rsp_rdata !== exp_data[int'(rsp_id)]) begin
          errors = errors + 1;
          if (errors < 8) $display("DDR5MC SB ERROR: id %0d read data %h expected %h", rsp_id, rsp_rdata, exp_data[int'(rsp_id)]);
        end
        exp_data.delete(int'(rsp_id));
        exp_write.delete(int'(rsp_id));
        outstanding = outstanding - 1;
        completed = completed + 1;
      end
    end
    // PHY initiated update requests (a test pin of the PHY module)
    phyupd_go <= 0;
    if (phyupd > 0 && mc_init_done) begin
      phycnt = phycnt + 1;
      if (phycnt >= phyupd) begin phycnt = 0; phyupd_go <= 1; end
    end
    req_valid <= 0;
    case (st)
      S_INIT: if (mc_init_done) begin
        st <= S_GEN;
        rs = {32'(seed), 32'h2545f491} ^ 64'h9e3779b97f4a7c15;
        for (int i = 0; i < 4; i++) rs = xs(rs);
      end
      S_GEN: begin
        if (gapcnt > 0) gapcnt = gapcnt - 1;
        else if (sent < nops) begin
          if (!pend_have) make_request();
          req_valid <= 1; req_write <= pend_write; req_bg <= pend_bg; req_ba <= pend_ba; req_row <= pend_row; req_col <= pend_col;
          req_id <= 16'(pend_id); req_wdata <= pend_data;
          st <= S_WAIT1;
        end else if (completed == nops) begin
          drain = 0;
          st <= S_DRAIN;
        end
      end
      S_WAIT1: st <= S_WAIT2;   // the core samples req_valid at this edge and answers after it
      S_DRAIN: begin
        drain = drain + 1;
        if (drain >= 400) st <= S_DONE;
      end
      S_DONE: begin
        st <= S_DONE;
        $display("DDR5MC SB sent %0d (writes %0d reads %0d) completed %0d outstanding %0d naks %0d errors %0d", sent, writes, reads, completed, outstanding, naks, errors);
        if (errors == 0 && outstanding == 0 && completed == nops && sent == nops) $display("DDR5MC-E2E: PASS");
        else $display("DDR5MC-E2E: FAIL");
        $finish;
      end
      default: ;
    endcase
  end
endmodule
