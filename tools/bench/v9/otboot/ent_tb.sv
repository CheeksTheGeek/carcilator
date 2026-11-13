module tb;
  import tlul_pkg::*;
  logic clk = 0, rst_n = 0;
  always #5 clk = ~clk;

  // entropy path
  entropy_src_pkg::entropy_src_rng_req_t es_rng_req;
  entropy_src_pkg::entropy_src_rng_rsp_t es_rng_rsp;
  logic es_rng_fips;
  rng #(.EntropyStreams(ast_pkg::EntropyStreams)) u_rng (
    .clk_i(clk), .rst_ni(rst_n), .clk_ast_rng_i(clk), .rst_ast_rng_ni(rst_n),
    .rng_en_i(es_rng_req.rng_enable), .rng_fips_i(es_rng_fips), .scan_mode_i(1'b0),
    .rng_b_o(es_rng_rsp.rng_b), .rng_val_o(es_rng_rsp.rng_valid));

  csrng_pkg::csrng_req_t [1:0] cs_cmd_req;
  csrng_pkg::csrng_rsp_t [1:0] cs_cmd_rsp;
  entropy_src_pkg::entropy_src_hw_if_req_t es_hw_req;
  entropy_src_pkg::entropy_src_hw_if_rsp_t es_hw_rsp;
  logic cs_aes_halt_req, cs_aes_halt_rsp;
  edn_pkg::edn_req_t [7:0] edn_req;
  edn_pkg::edn_rsp_t [7:0] edn_rsp;
  prim_alert_pkg::alert_rx_t [1:0] a_rx;
  prim_alert_pkg::alert_tx_t [1:0] a_tx_es, a_tx_cs, a_tx_edn;
  assign a_rx = '0;

  tl_h2d_t es_h, cs_h, ed_h, es_raw, cs_raw, ed_raw;
  tl_d2h_t es_d, cs_d, ed_d;
  tlul_cmd_intg_gen g_es (.tl_i(es_raw), .tl_o(es_h));
  tlul_cmd_intg_gen g_cs (.tl_i(cs_raw), .tl_o(cs_h));
  tlul_cmd_intg_gen g_ed (.tl_i(ed_raw), .tl_o(ed_h));

  entropy_src #(.AlertAsyncOn(2'b11), .EsFifoDepth(3), .DistrFifoDepth(2), .Stub(1'b0)) u_es (
    .clk_i(clk), .rst_ni(rst_n),
    .tl_i(es_h), .tl_o(es_d),
    .intr_es_entropy_valid_o(), .intr_es_health_test_failed_o(), .intr_es_observe_fifo_ready_o(), .intr_es_fatal_err_o(),
    .alert_tx_o(a_tx_es), .alert_rx_i(a_rx),
    .entropy_src_hw_if_i(es_hw_req), .entropy_src_hw_if_o(es_hw_rsp),
    .cs_aes_halt_o(cs_aes_halt_req), .cs_aes_halt_i(cs_aes_halt_rsp),
    .entropy_src_rng_o(es_rng_req), .entropy_src_rng_i(es_rng_rsp),
    .entropy_src_xht_o(), .entropy_src_xht_i(entropy_src_pkg::ENTROPY_SRC_XHT_RSP_DEFAULT),
    .otp_en_entropy_src_fw_read_i(prim_mubi_pkg::MuBi8True), .otp_en_entropy_src_fw_over_i(prim_mubi_pkg::MuBi8True),
    .rng_fips_o(es_rng_fips));

  csrng #(.AlertAsyncOn(2'b11), .SBoxImpl(aes_pkg::SBoxImplCanright)) u_cs (
    .clk_i(clk), .rst_ni(rst_n),
    .tl_i(cs_h), .tl_o(cs_d),
    .intr_cs_cmd_req_done_o(), .intr_cs_entropy_req_o(), .intr_cs_hw_inst_exc_o(), .intr_cs_fatal_err_o(),
    .alert_tx_o(a_tx_cs), .alert_rx_i(a_rx),
    .csrng_cmd_i(cs_cmd_req), .csrng_cmd_o(cs_cmd_rsp),
    .entropy_src_hw_if_o(es_hw_req), .entropy_src_hw_if_i(es_hw_rsp),
    .cs_aes_halt_i(cs_aes_halt_req), .cs_aes_halt_o(cs_aes_halt_rsp),
    .otp_en_csrng_sw_app_read_i(prim_mubi_pkg::MuBi8True), .lc_hw_debug_en_i(lc_ctrl_pkg::Off));
  assign cs_cmd_req[1] = '0;

  edn #(.AlertAsyncOn(2'b11)) u_edn0 (
    .clk_i(clk), .rst_ni(rst_n),
    .tl_i(ed_h), .tl_o(ed_d),
    .intr_edn_cmd_req_done_o(), .intr_edn_fatal_err_o(),
    .alert_tx_o(a_tx_edn), .alert_rx_i(a_rx),
    .csrng_cmd_o(cs_cmd_req[0]), .csrng_cmd_i(cs_cmd_rsp[0]),
    .edn_i(edn_req), .edn_o(edn_rsp));

  `define TLW(name, raw, rsp) \
    task automatic name(input bit we, input [31:0] addr, input [31:0] wdata); \
      @(negedge clk); \
      raw = '0; raw.a_valid = 1; raw.a_opcode = we ? PutFullData : Get; raw.a_size = 2; raw.a_address = addr; raw.a_mask = 4'hf; \
      raw.a_data = wdata; raw.d_ready = 1; raw.a_user.instr_type = prim_mubi_pkg::MuBi4False; \
      forever begin #4; if (rsp.a_ready) begin @(negedge clk); break; end @(negedge clk); end \
      raw.a_valid = 0; \
      while (!rsp.d_valid) @(negedge clk); \
      if (!we || rsp.d_error) $display("TL %s %s addr=%h -> %h err=%b t=%0t", `"name`", we ? "WR" : "RD", addr, rsp.d_data, rsp.d_error, $time); \
    endtask
  `TLW(tl_es, es_raw, es_d)
  `TLW(tl_cs, cs_raw, cs_d)
  `TLW(tl_ed, ed_raw, ed_d)

  int unsigned cyc = 0;
  always @(posedge clk) cyc <= cyc + 1;
  int nval = 0, nes = 0;
  always @(posedge clk) begin
    if (es_rng_rsp.rng_valid) nval++;
    if (es_hw_rsp.es_ack) nes++;
  end
  initial begin
    es_raw = '0; cs_raw = '0; ed_raw = '0; edn_req = '0;
    #100 rst_n = 1;
    repeat (20) @(negedge clk);
    tl_es(1, 32'h24, 32'h02649999);
    tl_es(1, 32'h20, 32'h6);
    tl_cs(1, 32'h14, 32'h9666);
    tl_ed(1, 32'h14, 32'h9966);
    edn_req[0].edn_req = 1;
    for (int i = 0; i < 200; i++) begin
      repeat (500) @(negedge clk);
      $display("cyc=%0d rng_val_cnt=%0d es_ack_cnt=%0d es_hw_req=%b es_hw_rsp.ack=%b edn_ack=%b rng_en=%b srate_value=%0d",
               cyc, nval, nes, es_hw_req.es_req, es_hw_rsp.es_ack, edn_rsp[0].edn_ack, es_rng_req.rng_enable, u_rng.srate_value);
      if (edn_rsp[0].edn_ack) begin $display("EDN ACK at cyc=%0d", cyc); break; end
    end
    $finish;
  end
endmodule
