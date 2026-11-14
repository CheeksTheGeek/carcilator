// Copyright lowRISC contributors (OpenTitan project).
// Licensed under the Apache License, Version 2.0, see LICENSE for details.
// SPDX-License-Identifier: Apache-2.0

module chip_sim_tb;
  // Clock and Reset
  logic clk_i = 0;
  logic rst_ni = 1;

  logic [31:0]  cio_gpio_p2d, cio_gpio_d2p, cio_gpio_en_d2p;
  logic [31:0]  cio_gpio_pull_en, cio_gpio_pull_select;
  logic cio_uart_rx_p2d, cio_uart_tx_d2p, cio_uart_tx_en_d2p;

  logic cio_spi_device_sck_p2d, cio_spi_device_csb_p2d;
  logic cio_spi_device_sdi_p2d;
  logic cio_spi_device_sdo_d2p, cio_spi_device_sdo_en_d2p;

  logic cio_usbdev_sense_p2d;
  logic cio_usbdev_se0_d2p;
  logic cio_usbdev_dp_pullup_d2p;
  logic cio_usbdev_dn_pullup_d2p;
  logic cio_usbdev_rx_enable_d2p;
  logic cio_usbdev_tx_use_d_se0_d2p;
  logic cio_usbdev_d_p2d, cio_usbdev_d_d2p, cio_usbdev_d_en_d2p;
  logic cio_usbdev_dp_p2d, cio_usbdev_dp_d2p, cio_usbdev_dp_en_d2p;
  logic cio_usbdev_dn_p2d, cio_usbdev_dn_d2p, cio_usbdev_dn_en_d2p;

  chip_earlgrey_verilator u_dut (
    .clk_i,
    .rst_ni,

    // communication with GPIO
    .cio_gpio_p2d_i(cio_gpio_p2d),
    .cio_gpio_d2p_o(cio_gpio_d2p),
    .cio_gpio_en_d2p_o(cio_gpio_en_d2p),
    .cio_gpio_pull_en_o(cio_gpio_pull_en),
    .cio_gpio_pull_select_o(cio_gpio_pull_select),

    // communication with UART
    .cio_uart_rx_p2d_i(cio_uart_rx_p2d),
    .cio_uart_tx_d2p_o(cio_uart_tx_d2p),

    // communication with SPI
    .cio_spi_device_sck_p2d_i(cio_spi_device_sck_p2d),
    .cio_spi_device_csb_p2d_i(cio_spi_device_csb_p2d),
    .cio_spi_device_sdi_p2d_i(cio_spi_device_sdi_p2d),
    .cio_spi_device_sdo_d2p_o(cio_spi_device_sdo_d2p),
    .cio_spi_device_sdo_en_d2p_o(cio_spi_device_sdo_en_d2p),

    // communication with USB
    .cio_usbdev_sense_p2d_i(cio_usbdev_sense_p2d),
    .cio_usbdev_dp_pullup_d2p_o(cio_usbdev_dp_pullup_d2p),
    .cio_usbdev_dn_pullup_d2p_o(cio_usbdev_dn_pullup_d2p),
    .cio_usbdev_dp_p2d_i(cio_usbdev_dp_p2d),
    .cio_usbdev_dp_d2p_o(cio_usbdev_dp_d2p),
    .cio_usbdev_dp_en_d2p_o(cio_usbdev_dp_en_d2p),
    .cio_usbdev_dn_p2d_i(cio_usbdev_dn_p2d),
    .cio_usbdev_dn_d2p_o(cio_usbdev_dn_d2p),
    .cio_usbdev_dn_en_d2p_o(cio_usbdev_dn_en_d2p),
    .cio_usbdev_d_p2d_i(cio_usbdev_d_p2d),
    .cio_usbdev_d_d2p_o(cio_usbdev_d_d2p),
    .cio_usbdev_d_en_d2p_o(cio_usbdev_d_en_d2p),
    .cio_usbdev_se0_d2p_o(cio_usbdev_se0_d2p),
    .cio_usbdev_rx_enable_d2p_o(cio_usbdev_rx_enable_d2p),
    .cio_usbdev_tx_use_d_se0_d2p_o(cio_usbdev_tx_use_d_se0_d2p)
  );

  assign cio_gpio_p2d = 32'h0;

  // UART DPI
`define UART0_PATH u_dut.top_earlgrey.u_uart0.uart_core.uart_tx
  always @(posedge `UART0_PATH.clk_i) begin
    if (`UART0_PATH.rst_ni) begin
      if (`UART0_PATH.wr) begin
        $write("%c", `UART0_PATH.wr_data);
      end
    end
  end

  // SPI DPI
  assign cio_spi_device_sck_p2d = 1'b0;
  assign cio_spi_device_csb_p2d = 1'b0;
  assign cio_spi_device_sdi_p2d = 1'b0;

  // USB DPI
  assign cio_usbdev_dp_p2d = 1'b0;
  assign cio_usbdev_dn_p2d = 1'b0;
  assign cio_usbdev_d_p2d = 1'b0;
  assign cio_usbdev_sense_p2d = 1'b0;

  `define RV_CORE_IBEX      u_dut.top_earlgrey.u_rv_core_ibex
  `define SIM_SRAM_IF       u_sim_sram.u_sim_sram_if

  // Detect SW test termination.
  sim_sram u_sim_sram (
    .clk_i    (`RV_CORE_IBEX.clk_i),
    .rst_ni   (`RV_CORE_IBEX.rst_ni),
    .tl_in_i  (tlul_pkg::tl_h2d_t'(`RV_CORE_IBEX.u_tlul_req_buf.out_o)),
    .tl_in_o  (),
    .tl_out_o (),
    .tl_out_i ()

  );

  // Connect the sim SRAM directly inside rv_core_ibex.
  assign u_dut.top_earlgrey.u_rv_core_ibex.tl_win_d2h = u_sim_sram.tl_in_o;

  // Instantiate the SW test status interface & connect signals from sim_sram_if instance
  // instantiated inside sim_sram. Bind would have worked nicely here, but Verilator segfaults
  // when trace is enabled (#3951).
  sw_test_status_if u_sw_test_status_if (
    .clk_i    (`SIM_SRAM_IF.clk_i),
    .rst_ni   (`SIM_SRAM_IF.rst_ni),
    .fetch_en (1'b0),
    .wr_valid (`SIM_SRAM_IF.wr_valid),
    .addr     (`SIM_SRAM_IF.tl_h2d.a_address),
    .data     (`SIM_SRAM_IF.tl_h2d.a_data[15:0])
  );

  // Set the start address of the simulation SRAM.
  // Use offset 0 within the sim SRAM for SW test status indication.
  initial begin
    `SIM_SRAM_IF.start_addr = `VERILATOR_TEST_STATUS_ADDR;
    u_sw_test_status_if.sw_test_status_addr = `SIM_SRAM_IF.start_addr;
  end

  always @(posedge clk_i) begin
    if (u_sw_test_status_if.sw_test_done_q) begin
      $display("%0t: Verilator sim termination requested", $time);
      $display("Your simulation wrote to 0x%h", u_sw_test_status_if.sw_test_status_addr);
      dv_test_status_pkg::dv_test_status(u_sw_test_status_if.sw_test_passed);
      $finish;
    end
  end

  `undef RV_CORE_IBEX
  `undef SIM_SRAM_IF

  initial begin
    $readmemh(
      "rom.vmem",
      u_dut.top_earlgrey.u_rom_ctrl.gen_rom_scramble_enabled.u_rom.u_rom
        .u_prim_rom.gen_generic.u_impl_generic.mem
    );
    $readmemh(
      "otp.vmem",
      u_dut.top_earlgrey.u_otp_ctrl.u_otp.gen_generic.u_impl_generic
        .u_prim_ram_1p_adv.gen_ram_inst[0].u_mem.gen_generic.u_impl_generic.mem
    );
    $readmemh(
      "flash0.vmem",
      u_dut.top_earlgrey.u_flash_ctrl.u_eflash.u_flash.gen_generic.u_impl_generic
        .gen_prim_flash_banks[0].u_prim_flash_bank.u_mem.gen_generic.u_impl_generic.mem
    );

    begin
      int unsigned iterations;
      if ($value$plusargs("iterations=%d", iterations)) begin
        $display("Iterations: %0d", iterations);
        u_dut.top_earlgrey.u_flash_ctrl.u_eflash.u_flash.gen_generic.u_impl_generic
          .gen_prim_flash_banks[0].u_prim_flash_bank.u_mem.gen_generic.u_impl_generic.mem[16'hf1ff][31:0] = iterations;
      end
    end

    #10000;
    rst_ni = 0;
    #100;
    rst_ni = 1;
  end

  always #5 clk_i = ~clk_i;


  // v9-otrun lean probe (periodic dump, `+probe3`; the v9-otboot MON probe makes the model ~200x slower): every 20000 ticks print the
  // flash init chain (lcmgr FSM, busy bits, OTP KDI FSM, EDN states) so a stall shows where the chain stops.
  `define TOP3 u_dut.top_earlgrey
  `define FC3 `TOP3.u_flash_ctrl
  bit p3 = $test$plusargs("probe3");
  initial if (p3) forever begin
    #20000;
    $display("P3 t=%0t lcmgr=%b seedcnt=%b busy=%b ibusy=%b init=%b kdi=%b es=%b cs=%b edn0=%b otp_edn_req=%b req=%b done=%b rvalid=%b",
      $time, `FC3.u_flash_hw_if.state_q, `FC3.u_flash_hw_if.seed_cnt_q, `FC3.flash_phy_busy, `FC3.ctrl_init_busy,
      `FC3.u_flash_hw_if.initialized_o, `TOP3.u_otp_ctrl.u_otp_ctrl_kdi.state_q,
      `TOP3.u_entropy_src.u_entropy_src_core.es_main_sm_state, `TOP3.u_csrng.u_csrng_core.cs_main_sm_state,
      `TOP3.u_edn0.u_edn_core.edn_main_sm_state, `TOP3.u_otp_ctrl.edn_o,
      `FC3.u_flash_hw_if.req_o, `FC3.u_flash_hw_if.done_i, `FC3.u_flash_hw_if.rvalid_i);
  end

  `define IC `TOP3.u_rv_core_ibex.u_core.u_ibex_core
  initial if (p3) forever begin
    #2000;
    $display("P4 t=%0t pc_if=%h pc_id=%h idv=%b ireq=%b ignt=%b irv=%b dreq=%b dgnt=%b drv=%b", $time, `IC.pc_if, `IC.pc_id,
      `IC.instr_valid_id, `IC.instr_req_o, `IC.instr_gnt_i, `IC.instr_rvalid_i, `IC.data_req_o, `IC.data_gnt_i, `IC.data_rvalid_i);
  end
  initial if (p3) forever begin
    #2000;
    $display("P5 t=%0t ctrl=%b wfi=%b irqp=%b instr=%h pcset=%b iferr=%b halt=%b", $time, `IC.id_stage_i.controller_i.ctrl_fsm_cs,
      `IC.id_stage_i.controller_i.wfi_insn_i, `IC.id_stage_i.controller_i.irq_pending_i, 
      `IC.id_stage_i.instr_rdata_i, `IC.id_stage_i.controller_i.pc_set_o, `IC.id_stage_i.controller_i.instr_fetch_err_i,
      `IC.id_stage_i.controller_i.halt_if);
  end
  // retired-instruction trace of a window (`+trace3=<from>:<to>`, ticks): pc, insn, memory address/read data, rd write
  longint tr_from = 0, tr_to = 0;
  initial if ($value$plusargs("tr_from=%d", tr_from)) void'($value$plusargs("tr_to=%d", tr_to));
  always @(posedge clk_i) if (tr_to != 0 && $time >= tr_from && $time <= tr_to && `IC.rvfi_valid)
    $display("R t=%0t pc=%h insn=%h rd=%0d wd=%h ma=%h mr=%h", $time, `IC.rvfi_pc_rdata, `IC.rvfi_insn, `IC.rvfi_rd_addr, `IC.rvfi_rd_wdata, `IC.rvfi_mem_addr, `IC.rvfi_mem_rdata);
  `define SNK u_sim_sram.gen_no_sram.u_tlul_sink
  always @(posedge clk_i) if (tr_to != 0 && $time >= tr_from && $time <= tr_to && (u_sim_sram.tl_in_i.a_valid || u_sim_sram.tl_in_o.d_valid))
    $display("S t=%0t av=%b aop=%b aaddr=%h amask=%h auser=%h | aready=%b dv=%b dop=%b derr=%b ddata=%h duser=%h | pend=%b derrq=%b tlerr=%b ae=%b wm=%b mm=%b | win_err=%b win_data=%h",
      $time, u_sim_sram.tl_in_i.a_valid, u_sim_sram.tl_in_i.a_opcode, u_sim_sram.tl_in_i.a_address, u_sim_sram.tl_in_i.a_mask, u_sim_sram.tl_in_i.a_user,
      u_sim_sram.tl_in_o.a_ready, u_sim_sram.tl_in_o.d_valid, u_sim_sram.tl_in_o.d_opcode, u_sim_sram.tl_in_o.d_error, u_sim_sram.tl_in_o.d_data, u_sim_sram.tl_in_o.d_user,
      `SNK.pending, `SNK.d_error_q, `SNK.tl_err, `SNK.addr_align_err, `SNK.wr_mask_err, `SNK.malformed_meta_err,
      u_dut.top_earlgrey.u_rv_core_ibex.tl_win_d2h.d_error, u_dut.top_earlgrey.u_rv_core_ibex.tl_win_d2h.d_data);
`include "__rtlmeter_top_include.vh"

endmodule // chip_sim_tb
