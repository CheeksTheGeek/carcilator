// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Self-check of qdma_user: several AXI4 write / read bursts open at once (answers out of order across ids, interleaved read data), packets
// held and looped back to back with their completions, and the AXI4-Lite register block.
// iverilog -g2012 -P tb_qdma_user.W=512 -o tb rtl/qdma_ref/tb_qdma_user.sv rtl/qdma_ref/qdma_user.sv && timeout 60 vvp tb   (W = 128 / 256 / 512)
`timescale 1ns/1ps
module tb_qdma_user #(parameter int W = 512);
  localparam int BB = W / 8;
  logic clk = 0, rstn = 0;
  always #2 clk = ~clk;
  logic [3:0] awid = 0, arid = 0;
  logic [63:0] awaddr = 0, araddr = 0;
  logic [7:0] awlen = 0, arlen = 0;
  logic awvalid = 0, wvalid = 0, wlast = 0, bready = 1, arvalid = 0, rready = 1;
  logic [W-1:0] wdata = 0;
  logic [BB-1:0] wstrb = '1;
  wire awready, wready, bvalid, arready, rvalid, rlast;
  wire [3:0] bid, rid;
  wire [1:0] bresp, rresp;
  wire [W-1:0] rdata;
  logic [W-1:0] h2c_data = 0; logic [10:0] h2c_qid = 0; logic [5:0] h2c_mty = 0; logic h2c_valid = 0, h2c_last = 0, h2c_zero = 0;
  wire h2c_ready;
  wire [W-1:0] c2h_data; wire [511:0] cm_data; wire [15:0] c2h_len, cm_id; wire [10:0] c2h_qid, cm_qid; wire c2h_has_cmpt, c2h_valid, c2h_last, cm_valid;
  wire [5:0] c2h_mty; wire [1:0] cm_type;
  logic c2h_ready = 1, cm_ready = 1;
  // AXI4-Lite
  logic [31:0] lw_a = 0, lw_d = 0, lr_a = 0; logic [3:0] lw_s = 4'hf; logic law = 0, lww = 0, lbready = 1, lar = 0, lrready = 1;
  wire lawready, lwready, lbvalid, larready, lrvalid; wire [1:0] lbresp, lrresp; wire [31:0] lrdata;
  int errors = 0;

  qdma_user #(.W(W)) dut (
    .axi_aclk(clk), .axi_aresetn(rstn),
    .m_axi_awid(awid), .m_axi_awaddr(awaddr), .m_axi_awlen(awlen), .m_axi_awsize(3'(BB == 64 ? 6 : BB == 32 ? 5 : 4)), .m_axi_awburst(2'b01), .m_axi_awvalid(awvalid), .m_axi_awready(awready),
    .m_axi_wdata(wdata), .m_axi_wstrb(wstrb), .m_axi_wlast(wlast), .m_axi_wvalid(wvalid), .m_axi_wready(wready),
    .m_axi_bid(bid), .m_axi_bresp(bresp), .m_axi_bvalid(bvalid), .m_axi_bready(bready),
    .m_axi_arid(arid), .m_axi_araddr(araddr), .m_axi_arlen(arlen), .m_axi_arsize(3'(BB == 64 ? 6 : BB == 32 ? 5 : 4)), .m_axi_arburst(2'b01), .m_axi_arvalid(arvalid), .m_axi_arready(arready),
    .m_axi_rid(rid), .m_axi_rdata(rdata), .m_axi_rresp(rresp), .m_axi_rlast(rlast), .m_axi_rvalid(rvalid), .m_axi_rready(rready),
    .m_axil_awaddr(lw_a), .m_axil_awprot(3'd0), .m_axil_awvalid(law), .m_axil_awready(lawready), .m_axil_wdata(lw_d), .m_axil_wstrb(lw_s),
    .m_axil_wvalid(lww), .m_axil_wready(lwready), .m_axil_bvalid(lbvalid), .m_axil_bresp(lbresp), .m_axil_bready(lbready),
    .m_axil_araddr(lr_a), .m_axil_arprot(3'd0), .m_axil_arvalid(lar), .m_axil_arready(larready), .m_axil_rdata(lrdata), .m_axil_rresp(lrresp),
    .m_axil_rvalid(lrvalid), .m_axil_rready(lrready),
    .m_axis_h2c_tdata(h2c_data), .m_axis_h2c_tuser_qid(h2c_qid), .m_axis_h2c_tuser_err(1'b0), .m_axis_h2c_tuser_mty(h2c_mty),
    .m_axis_h2c_tuser_zero_byte(h2c_zero), .m_axis_h2c_tvalid(h2c_valid), .m_axis_h2c_tlast(h2c_last), .m_axis_h2c_tready(h2c_ready),
    .s_axis_c2h_tdata(c2h_data), .s_axis_c2h_ctrl_len(c2h_len), .s_axis_c2h_ctrl_qid(c2h_qid), .s_axis_c2h_ctrl_has_cmpt(c2h_has_cmpt),
    .s_axis_c2h_ctrl_marker(), .s_axis_c2h_ctrl_port_id(), .s_axis_c2h_mty(c2h_mty), .s_axis_c2h_tvalid(c2h_valid), .s_axis_c2h_tlast(c2h_last),
    .s_axis_c2h_tready(c2h_ready),
    .s_axis_c2h_cmpt_tdata(cm_data), .s_axis_c2h_cmpt_size(), .s_axis_c2h_cmpt_ctrl_qid(cm_qid), .s_axis_c2h_cmpt_ctrl_cmpt_type(cm_type),
    .s_axis_c2h_cmpt_ctrl_wait_pld_pkt_id(cm_id), .s_axis_c2h_cmpt_ctrl_port_id(), .s_axis_c2h_cmpt_ctrl_marker(), .s_axis_c2h_cmpt_ctrl_user_trig(),
    .s_axis_c2h_cmpt_ctrl_col_idx(), .s_axis_c2h_cmpt_ctrl_err_idx(), .s_axis_c2h_cmpt_ctrl_no_wrb_marker(), .s_axis_c2h_cmpt_tvalid(cm_valid),
    .s_axis_c2h_cmpt_tready(cm_ready), .tm_dsc_sts_rdy(), .qsts_out_rdy());

  task automatic expect_eq(input [511:0] got, input [511:0] want, input string what);
    if (got !== want) begin errors++; $display("FAIL %s: got %h want %h", what, got, want); end
  endtask

  function automatic [W-1:0] pat(input int seed, input int beat);
    logic [W-1:0] v;
    for (int k = 0; k < BB; k++) v[8*k +: 8] = 8'(seed * 37 + beat * BB + k);
    return v;
  endfunction

  // ---- AXI bursts: 4 writes then 4 reads, the address phases issued back to back, W data afterwards in AW order
  logic [3:0] b_seen_id [8]; int b_n = 0;
  always @(posedge clk) if (bvalid && bready) begin b_seen_id[b_n] <= bid; b_n <= b_n + 1; end
  int r_beats = 0, r_last_n = 0, r_inter = 0;
  logic [3:0] r_prev_id; logic r_prev_mid = 0;
  int r_cnt [16];                      // beats seen per id
  // what the beat k of id i must be: ids 1..4 read their own written data, id 5 reads burst A (id 1's data) then burst B (id 2's)
  function automatic [W-1:0] exp_beat(input int id, input int k);
    if (id == 5) return k < 3 ? pat(1, k) : pat(2, k - 3);
    return pat(id, k);
  endfunction
  initial for (int i = 0; i < 16; i++) r_cnt[i] = 0;
  always @(posedge clk) if (rvalid && rready) begin
    if (r_prev_mid && rid !== r_prev_id) r_inter <= r_inter + 1;
    r_prev_id <= rid; r_prev_mid <= !rlast;
    expect_eq(rdata, exp_beat(int'(rid), r_cnt[rid]), $sformatf("read data of id %0d beat %0d", rid, r_cnt[rid]));
    r_cnt[rid] = r_cnt[rid] + 1;
    if (rlast) r_last_n <= r_last_n + 1;
    r_beats <= r_beats + 1;
  end

  task automatic lite_write(input [31:0] a, input [31:0] d, input [3:0] s);
    @(posedge clk); lw_a <= a; lw_d <= d; lw_s <= s; law <= 1; lww <= 1;
    @(posedge clk); while (!(lawready && lwready)) @(posedge clk);
    law <= 0; lww <= 0;
    while (!lbvalid) @(posedge clk);
    @(posedge clk);
  endtask
  task automatic lite_read(input [31:0] a, output [31:0] d, output [1:0] resp);
    @(posedge clk); lr_a <= a; lar <= 1;
    @(posedge clk); while (!larready) @(posedge clk);
    lar <= 0;
    while (!lrvalid) @(posedge clk);
    d = lrdata; resp = lrresp;
    @(posedge clk);
  endtask

  // packets captured on the C2H side
  int c2h_beats = 0, cmpts = 0, c2h_pkts = 0;
  logic [W-1:0] c2h_log [32];
  logic [15:0] len_log [8]; logic [10:0] qid_log [8];
  logic [15:0] id_log [8];
  always @(posedge clk) begin
    if (c2h_valid && c2h_ready) begin
      if (c2h_beats < 32) c2h_log[c2h_beats] <= c2h_data;
      if (c2h_last) begin len_log[c2h_pkts] <= c2h_len; qid_log[c2h_pkts] <= c2h_qid; c2h_pkts <= c2h_pkts + 1; end
      c2h_beats <= c2h_beats + 1;
    end
    if (cm_valid && cm_ready) begin
      id_log[cmpts] <= cm_id;
      expect_eq({496'd0, cm_data[19:4]}, {496'd0, len_log[cmpts]}, "cmpt length");
      cmpts <= cmpts + 1;
    end
  end

  task automatic send_pkt(input int beats, input [5:0] mty, input [10:0] qid, input int seed);
    for (int b = 0; b < beats; b++) begin
      logic taken;
      taken = 0;
      while (!taken) begin
        @(negedge clk);
        h2c_valid = 1; h2c_qid = qid; h2c_last = (b == beats - 1); h2c_mty = (b == beats - 1) ? mty : 6'd0;
        h2c_data = pat(seed, b);
        #0 taken = h2c_ready;
        @(posedge clk);
      end
    end
    @(negedge clk); h2c_valid = 0; h2c_last = 0;
  endtask

  logic [31:0] v; logic [1:0] rs;
  int max_c2h_gap = 0;
  initial begin
    repeat (4) @(posedge clk); rstn <= 1; repeat (3) @(posedge clk);
    // 4 write bursts (ids 1..4, 5 beats each at 0x1000 * id), all addresses issued first
    for (int i = 1; i <= 4; i++) begin
      awid <= 4'(i); awaddr <= 64'h1000 * i + 3; awlen <= 8'd4; awvalid <= 1;
      @(posedge clk); while (!awready) @(posedge clk);
    end
    awvalid <= 0;
    for (int i = 1; i <= 4; i++) begin
      for (int b = 0; b <= 4; b++) begin
        wvalid <= 1; wlast <= (b == 4); wdata <= pat(i, b); wstrb <= '1;
        @(posedge clk); while (!wready) @(posedge clk);
      end
    end
    wvalid <= 0; wlast <= 0;
    repeat (500) @(posedge clk);                       // (a lone finished burst is answered after at most 400 cycles)
    if (b_n !== 4) begin errors++; $display("FAIL %0d write responses", b_n); end
    begin : chk_b
      bit seen [16];
      for (int i = 0; i < 16; i++) seen[i] = 0;
      for (int i = 0; i < 4; i++) seen[b_seen_id[i]] = 1;
      for (int i = 1; i <= 4; i++) if (!seen[i]) begin errors++; $display("FAIL no response for id %0d", i); end
    end
    // 4 read bursts open at once (4, 3, 2 and 1 beats: the short ones finish first) and, behind them, two bursts of ONE id (5) that
    // must come back in order and not interleaved with each other
    for (int i = 1; i <= 4; i++) begin
      arid <= 4'(i); araddr <= 64'h1000 * i + 3; arlen <= 8'(4 - i); arvalid <= 1;
      @(posedge clk); while (!arready) @(posedge clk);
    end
    arid <= 4'd5; araddr <= 64'h1000 + 3; arlen <= 8'd2; arvalid <= 1;
    @(posedge clk); while (!arready) @(posedge clk);
    arid <= 4'd5; araddr <= 64'h2000 + 3; arlen <= 8'd2; arvalid <= 1;
    @(posedge clk); while (!arready) @(posedge clk);
    arvalid <= 0;
    repeat (80) @(posedge clk);
    if (r_beats !== 4 + 3 + 2 + 1 + 3 + 3) begin errors++; $display("FAIL %0d read beats", r_beats); end
    if (r_last_n !== 6) begin errors++; $display("FAIL %0d finished bursts", r_last_n); end
    // lite
    lite_read(32'h0, v, rs); expect_eq(v, 32'h0d3a0001, "ID"); expect_eq(rs, 0, "ID resp");
    lite_read(32'h4, v, rs); expect_eq(v, {2'b11, 14'd0, 16'(W)}, "CFG");
    lite_write(32'h10, 32'h11223344, 4'hf);
    lite_write(32'h10, 32'haabbccdd, 4'b0101);
    lite_read(32'h10, v, rs); expect_eq(v, 32'h11bb33dd, "scratch strobes");
    lite_write(32'h0, 32'h1, 4'hf);
    lite_read(32'h0, v, rs); expect_eq(v, 32'h0d3a0001, "ID is RO");
    lite_read(32'h200, v, rs); expect_eq(rs, 2, "unmapped read SLVERR");
    lite_read(32'h50, v, rs); expect_eq(v, 4, "write bursts counted");
    lite_read(32'h54, v, rs); if (v < 2) begin errors++; $display("FAIL write bursts open at once %0d", v); end
    lite_read(32'h58, v, rs); if (v < 1) begin errors++; $display("FAIL write responses in order only (%0d out of order)", v); end
    lite_read(32'h5c, v, rs); expect_eq(v, 6, "read bursts counted");
    lite_read(32'h60, v, rs); if (v < 2) begin errors++; $display("FAIL read bursts open at once %0d", v); end
    lite_read(32'h64, v, rs); if (v < 1) begin errors++; $display("FAIL read bursts finished in order only (%0d out of order)", v); end
    lite_read(32'h68, v, rs); if (v < 1 || r_inter < 1) begin errors++; $display("FAIL interleaved beats %0d / %0d", v, r_inter); end
    lite_write(32'h7c, 32'h1, 4'hf);
    lite_read(32'h50, v, rs); expect_eq(v, 0, "counters cleared");
    // stream: stall the C2H side, send three packets (3 beats / 1 beat / 2 beats), release: they leave back to back
    c2h_ready <= 0;
    send_pkt(3, 6'd10, 11'd7, 1);
    send_pkt(1, 6'd0, 11'd9, 50);
    send_pkt(2, 6'd4, 11'd8, 70);
    repeat (6) @(posedge clk);
    c2h_ready <= 1;
    wait (cmpts == 3); repeat (4) @(posedge clk);
    if (c2h_beats !== 6) begin errors++; $display("FAIL beats %0d", c2h_beats); end
    if (len_log[0] !== 3 * BB - 10 || len_log[1] !== BB || len_log[2] !== 2 * BB - 4) begin errors++; $display("FAIL lens %0d %0d %0d", len_log[0], len_log[1], len_log[2]); end
    if (qid_log[0] !== 7 || qid_log[1] !== 9 || qid_log[2] !== 8) begin errors++; $display("FAIL qids"); end
    if (id_log[0] !== 16'd1 || id_log[1] !== 16'd2 || id_log[2] !== 16'd3) begin errors++; $display("FAIL ids %0d %0d %0d", id_log[0], id_log[1], id_log[2]); end
    expect_eq(c2h_log[1], pat(1, 1), "looped beat 1");
    expect_eq(c2h_log[3], pat(50, 0), "looped beat of packet 2");
    expect_eq(c2h_log[5], pat(70, 1), "looped last beat of packet 3");
    lite_read(32'h40, v, rs); expect_eq(v, 3, "packets counted");
    lite_read(32'h44, v, rs); if (v < 2) begin errors++; $display("FAIL packets held %0d", v); end
    if (errors == 0) $display("QDMA_USER: PASS (W=%0d)", W); else $display("QDMA_USER: FAIL %0d", errors);
    $finish;
  end
  initial begin #400000; $display("QDMA_USER: TIMEOUT"); $finish; end
endmodule
