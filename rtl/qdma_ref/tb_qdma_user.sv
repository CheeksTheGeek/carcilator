// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Self-check of qdma_user: an AXI4 write + read burst through the memory and two H2C packets looped back with their completions.
// iverilog -g2012 -o tb rtl/qdma_ref/tb_qdma_user.sv rtl/qdma_ref/qdma_user.sv && timeout 60 vvp tb
`timescale 1ns/1ps
module tb_qdma_user;
  logic clk = 0, rstn = 0;
  always #2 clk = ~clk;
  logic [3:0] awid = 3, arid = 5;
  logic [63:0] awaddr = 0, araddr = 0;
  logic [7:0] awlen = 0, arlen = 0;
  logic awvalid = 0, wvalid = 0, wlast = 0, bready = 1, arvalid = 0, rready = 1;
  logic [511:0] wdata = 0;
  logic [63:0] wstrb = '1;
  wire awready, wready, bvalid, arready, rvalid, rlast;
  wire [3:0] bid, rid;
  wire [1:0] bresp, rresp;
  wire [511:0] rdata;
  logic [511:0] h2c_data = 0; logic [10:0] h2c_qid = 0; logic [5:0] h2c_mty = 0; logic h2c_valid = 0, h2c_last = 0, h2c_zero = 0;
  wire h2c_ready;
  wire [511:0] c2h_data, cm_data; wire [15:0] c2h_len, cm_id; wire [10:0] c2h_qid, cm_qid; wire c2h_has_cmpt, c2h_valid, c2h_last, cm_valid;
  wire [5:0] c2h_mty; wire [1:0] cm_type;
  logic c2h_ready = 1, cm_ready = 1;
  int errors = 0;

  qdma_user dut (
    .axi_aclk(clk), .axi_aresetn(rstn),
    .m_axi_awid(awid), .m_axi_awaddr(awaddr), .m_axi_awlen(awlen), .m_axi_awsize(3'd6), .m_axi_awburst(2'b01), .m_axi_awvalid(awvalid), .m_axi_awready(awready),
    .m_axi_wdata(wdata), .m_axi_wstrb(wstrb), .m_axi_wlast(wlast), .m_axi_wvalid(wvalid), .m_axi_wready(wready),
    .m_axi_bid(bid), .m_axi_bresp(bresp), .m_axi_bvalid(bvalid), .m_axi_bready(bready),
    .m_axi_arid(arid), .m_axi_araddr(araddr), .m_axi_arlen(arlen), .m_axi_arsize(3'd6), .m_axi_arburst(2'b01), .m_axi_arvalid(arvalid), .m_axi_arready(arready),
    .m_axi_rid(rid), .m_axi_rdata(rdata), .m_axi_rresp(rresp), .m_axi_rlast(rlast), .m_axi_rvalid(rvalid), .m_axi_rready(rready),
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

  // packets captured on the C2H side
  int c2h_beats = 0, cmpts = 0;
  logic [511:0] c2h_log [8];
  logic [31:0] len_log [4];
  logic [15:0] id_log [4];
  always @(posedge clk) begin
    if (c2h_valid && c2h_ready) begin
      if (c2h_beats < 8) c2h_log[c2h_beats] <= c2h_data;
      if (c2h_last) len_log[cmpts] <= {16'd0, c2h_len};
      c2h_beats <= c2h_beats + 1;
    end
    if (cm_valid && cm_ready) begin
      id_log[cmpts] <= cm_id;
      expect_eq({480'd0, cm_data[47:16]}, {496'd0, len_log[cmpts][15:0]} , "cmpt length");
      cmpts <= cmpts + 1;
    end
  end

  task automatic send_pkt(input int beats, input [5:0] mty, input [10:0] qid, input [7:0] seed);
    for (int b = 0; b < beats; b++) begin
      @(posedge clk);
      h2c_valid <= 1; h2c_qid <= qid; h2c_last <= (b == beats - 1); h2c_mty <= (b == beats - 1) ? mty : 6'd0;
      for (int k = 0; k < 64; k++) h2c_data[8*k +: 8] <= seed + 8'(b * 64 + k);
      while (!h2c_ready) @(posedge clk);
    end
    @(posedge clk); h2c_valid <= 0;
  endtask

  initial begin
    repeat (4) @(posedge clk); rstn <= 1; repeat (2) @(posedge clk);
    // AXI: write 2 beats at 0x1000, read them back
    awaddr <= 64'h1000; awlen <= 8'd1; awvalid <= 1; @(posedge clk); while (!awready) @(posedge clk); awvalid <= 0;
    for (int b = 0; b < 2; b++) begin
      wvalid <= 1; wlast <= (b == 1); for (int k = 0; k < 64; k++) wdata[8*k +: 8] <= 8'(b * 64 + k + 1);
      @(posedge clk); while (!wready) @(posedge clk);
    end
    wvalid <= 0; wlast <= 0;
    while (!bvalid) @(posedge clk);
    @(posedge clk);
    araddr <= 64'h1000; arlen <= 8'd1; arvalid <= 1; @(posedge clk); while (!arready) @(posedge clk); arvalid <= 0;
    for (int b = 0; b < 2; b++) begin
      while (!rvalid) @(posedge clk);
      begin
        logic [511:0] w; for (int k = 0; k < 64; k++) w[8*k +: 8] = 8'(b * 64 + k + 1);
        expect_eq(rdata, w, "axi read beat");
        if (rlast !== (b == 1)) begin errors++; $display("FAIL rlast"); end
      end
      @(posedge clk);
    end
    // stream: 3 beats with 10 bytes invalid in the last, then 1 beat with 0 invalid
    send_pkt(3, 6'd10, 11'd7, 8'd1);
    wait (cmpts == 1); repeat (2) @(posedge clk);
    send_pkt(1, 6'd0, 11'd9, 8'd50);
    wait (cmpts == 2); repeat (2) @(posedge clk);
    if (c2h_beats !== 4) begin errors++; $display("FAIL beats %0d", c2h_beats); end
    if (len_log[0] !== 32'd182 || len_log[1] !== 32'd64) begin errors++; $display("FAIL lens %0d %0d", len_log[0], len_log[1]); end
    if (id_log[0] !== 16'd1 || id_log[1] !== 16'd2) begin errors++; $display("FAIL ids"); end
    begin
      logic [511:0] w; for (int k = 0; k < 64; k++) w[8*k +: 8] = 8'(1 + 64 + k);
      expect_eq(c2h_log[1], w, "looped beat 1");
    end
    if (errors == 0) $display("QDMA_USER: PASS"); else $display("QDMA_USER: FAIL %0d", errors);
    $finish;
  end
  initial begin #200000; $display("QDMA_USER: TIMEOUT"); $finish; end
endmodule
