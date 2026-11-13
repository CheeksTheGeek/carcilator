module tb;
  import otp_ctrl_pkg::*;
  import otp_ctrl_reg_pkg::*;
  logic clk = 0, rst_n = 1;
  always #5 clk = ~clk;
  tlul_pkg::tl_h2d_t h2d_raw, h2d;
  tlul_pkg::tl_d2h_t d2h;
  tlul_cmd_intg_gen u_gen (.tl_i(h2d_raw), .tl_o(h2d));
  pwrmgr_pkg::pwr_otp_req_t pwr_req;
  pwrmgr_pkg::pwr_otp_rsp_t pwr_rsp;
  otp_ast_req_t ast_req;
  prim_alert_pkg::alert_rx_t [NumAlerts-1:0] alert_rx;
  prim_alert_pkg::alert_tx_t [NumAlerts-1:0] alert_tx;
  otp_lc_data_t lc_data;
  wire ext_v;
  assign alert_rx = '0;
  otp_ctrl dut (
    .clk_i(clk), .rst_ni(rst_n), .clk_edn_i(clk), .rst_edn_ni(rst_n),
    .edn_o(), .edn_i('0),
    .core_tl_i(h2d), .core_tl_o(d2h), .prim_tl_i('0), .prim_tl_o(),
    .intr_otp_operation_done_o(), .intr_otp_error_o(),
    .alert_rx_i(alert_rx), .alert_tx_o(alert_tx),
    .obs_ctrl_i('0), .otp_obs_o(),
    .otp_ast_pwr_seq_o(ast_req), .otp_ast_pwr_seq_h_i('{pwr_seq_h: ast_req.pwr_seq}),
    .pwr_otp_i(pwr_req), .pwr_otp_o(pwr_rsp),
    .lc_otp_vendor_test_i('0), .lc_otp_vendor_test_o(),
    .lc_otp_program_i('0), .lc_otp_program_o(),
    .lc_creator_seed_sw_rw_en_i(lc_ctrl_pkg::Off), .lc_owner_seed_sw_rw_en_i(lc_ctrl_pkg::Off),
    .lc_seed_hw_rd_en_i(lc_ctrl_pkg::Off), .lc_dft_en_i(lc_ctrl_pkg::Off),
    .lc_escalate_en_i(lc_ctrl_pkg::Off), .lc_check_byp_en_i(lc_ctrl_pkg::Off),
    .otp_lc_data_o(lc_data), .otp_keymgr_key_o(),
    .flash_otp_key_i('0), .flash_otp_key_o(), .sram_otp_key_i('0), .sram_otp_key_o(),
    .otbn_otp_key_i('0), .otbn_otp_key_o(), .otp_broadcast_o(),
    .otp_ext_voltage_h_io(ext_v),
    .scan_en_i(1'b0), .scan_rst_ni(1'b1), .scanmode_i(prim_mubi_pkg::MuBi4False),
    .cio_test_o(), .cio_test_en_o(), .cfg_i('0), .cfg_rsp_o());

  task automatic rd(input [31:0] addr);
    @(negedge clk);
    h2d_raw = '0;
    h2d_raw.a_valid = 1; h2d_raw.a_opcode = tlul_pkg::Get; h2d_raw.a_size = 2; h2d_raw.a_address = addr; h2d_raw.a_mask = 4'hf;
    h2d_raw.d_ready = 1;
    h2d_raw.a_user.instr_type = prim_mubi_pkg::MuBi4False;
    // a_ready is combinational on a_valid: sample it just before the edge
    forever begin
      #4; if (d2h.a_ready) begin @(negedge clk); break; end
      @(negedge clk);
    end
    h2d_raw.a_valid = 0;
    while (!d2h.d_valid) @(negedge clk);
    $display("t=%0t RD addr=%h data=%h err=%b", $time, addr, d2h.d_data, d2h.d_error);
  endtask

  initial begin
    $readmemh("otp.vmem", dut.u_otp.gen_generic.u_impl_generic.u_prim_ram_1p_adv.gen_ram_inst[0].u_mem.gen_generic.u_impl_generic.mem);
    #1 $display("MEM162..165 = %h %h %h %h", dut.u_otp.gen_generic.u_impl_generic.u_prim_ram_1p_adv.gen_ram_inst[0].u_mem.gen_generic.u_impl_generic.mem[162],
      dut.u_otp.gen_generic.u_impl_generic.u_prim_ram_1p_adv.gen_ram_inst[0].u_mem.gen_generic.u_impl_generic.mem[163],
      dut.u_otp.gen_generic.u_impl_generic.u_prim_ram_1p_adv.gen_ram_inst[0].u_mem.gen_generic.u_impl_generic.mem[164],
      dut.u_otp.gen_generic.u_impl_generic.u_prim_ram_1p_adv.gen_ram_inst[0].u_mem.gen_generic.u_impl_generic.mem[165]);
    h2d_raw = '0; pwr_req = '0;
    #10000 rst_n = 0; #100 rst_n = 1;
    #100 pwr_req.otp_init = 1;
    wait (pwr_rsp.otp_done);
    $display("t=%0t otp_done", $time);
    repeat (10) @(posedge clk);
    rd(32'h904); rd(32'h908); rd(32'h900); rd(32'h90c);
    $finish;
  end
  initial begin #300000 $display("TIMEOUT pwr_rsp=%b", pwr_rsp); $finish; end
  always @(posedge clk) if ($time > 35000 && $time < 36500)
    $display("  t=%0t h2d.a_valid=%b d2h.a_ready=%b d_valid=%b | win a_valid=%b a_ready=%b d_valid=%b | tlul req=%b gnt=%b rv=%b rerr=%b | err=%b", $time,
      h2d.a_valid, d2h.a_ready, d2h.d_valid, dut.tl_win_h2d.a_valid, dut.tl_win_d2h.a_ready, dut.tl_win_d2h.d_valid, dut.tlul_req, dut.tlul_gnt, dut.tlul_rvalid, dut.tlul_rerror, dut.intg_error);
  initial forever begin #20000 $display("t=%0t pwr_rsp=%b dai=%b a_ready=%b d_valid=%b a_valid=%b", $time, pwr_rsp, dut.u_otp_ctrl_dai.state_q, d2h.a_ready, d2h.d_valid, h2d.a_valid);
    $display("   tlul_req=%b gnt=%b rvalid=%b sel=%b preq=%b pgnt=%b addr=%h unbuf1_state=%b unbuf1_err=%b", dut.tlul_req, dut.tlul_gnt, dut.tlul_rvalid, dut.tlul_part_sel_oh, dut.part_tlul_req, dut.part_tlul_gnt, dut.tlul_addr, dut.gen_partitions[1].gen_unbuffered.u_part_unbuf.state_q, dut.gen_partitions[1].gen_unbuffered.u_part_unbuf.error_q); end
endmodule
