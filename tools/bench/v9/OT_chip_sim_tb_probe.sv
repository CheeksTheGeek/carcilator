// Copyright lowRISC contributors (OpenTitan project).
// Licensed under the Apache License, Version 2.0, see LICENSE for details.
// SPDX-License-Identifier: Apache-2.0

module chip_sim_tb;
  `define TOP u_dut.top_earlgrey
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
  assign `RV_CORE_IBEX.tl_win_d2h = u_sim_sram.tl_in_o;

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

  // v9-otboot testbench fix (RTLMeter source untouched): the flash macro model's memories (`prim_ram_1p` -> `logic [W-1:0] mem [D]`)
  // are never written for the info pages (flash lcmgr's seed pages) or past the program image, so a four-state simulator starts them at X
  // (LRM 6.8: variables of 4-state types, array elements included, default to X) where Verilator's two-state start gives 0.
  // flash_ctrl's init reads the seed info pages (StReadSeeds) and never finishes on X data. Zero them (Verilator's start value) before the
  // image is loaded.
  `define FZ(bk, ty) for (int i = 0; i < $size(`TOP.u_flash_ctrl.u_eflash.u_flash.gen_generic.u_impl_generic.gen_prim_flash_banks[bk].u_prim_flash_bank.gen_info_types[ty].u_info_mem.gen_generic.u_impl_generic.mem); i++) \
    `TOP.u_flash_ctrl.u_eflash.u_flash.gen_generic.u_impl_generic.gen_prim_flash_banks[bk].u_prim_flash_bank.gen_info_types[ty].u_info_mem.gen_generic.u_impl_generic.mem[i] = '0;
  `define FD(bk) for (int i = 0; i < $size(`TOP.u_flash_ctrl.u_eflash.u_flash.gen_generic.u_impl_generic.gen_prim_flash_banks[bk].u_prim_flash_bank.u_mem.gen_generic.u_impl_generic.mem); i++) \
    `TOP.u_flash_ctrl.u_eflash.u_flash.gen_generic.u_impl_generic.gen_prim_flash_banks[bk].u_prim_flash_bank.u_mem.gen_generic.u_impl_generic.mem[i] = '0;
  initial begin
    `FZ(0, 0) `FZ(0, 1) `FZ(0, 2) `FZ(1, 0) `FZ(1, 1) `FZ(1, 2)
    `FD(0) `FD(1)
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

  // v9-xarrf boot probes (RTLMeter source untouched; build with FILE_SUBST): with `+probe` the boot path signals every
  // 2000 clocks, with `+bound=N` a `$finish` after N clocks (so that a model that never boots exits normally and the
  // X census of a model built with CARC_XCENSUS dumps at exit). Without the plusargs the testbench is the stock one.
  longint unsigned pr_n = 0;
  bit pr_on = $test$plusargs("probe");
  int unsigned pr_bound = 0;
  initial void'($value$plusargs("bound=%d", pr_bound));
  always @(posedge clk_i) begin
    pr_n <= pr_n + 1;
    if (pr_on && pr_n % 2000 == 0)
      $display("PROBE n=%0d t=%0t clk_aon=%b por_n=%b rst_por_aon_n=%b rst_sys_n=%b rst_lc_n=%b clk_main=%b pwr_state=%b rom_done=%b pc_if=%h",
               pr_n, $time, u_dut.clk_aon, rst_ni,
               u_dut.top_earlgrey.u_rstmgr_aon.resets_o.rst_por_aon_n,
               u_dut.top_earlgrey.u_rstmgr_aon.resets_o.rst_sys_n,
               u_dut.top_earlgrey.u_rstmgr_aon.resets_o.rst_lc_n,
               u_dut.top_earlgrey.u_clkmgr_aon.clocks_o.clk_main_infra,
               u_dut.top_earlgrey.u_pwrmgr_aon.u_fsm.state_q,
               u_dut.top_earlgrey.rom_ctrl_pwrmgr_data,
               u_dut.top_earlgrey.u_rv_core_ibex.u_core.u_ibex_core.pc_if);
    if (pr_on && pr_n % 2000 == 0)
      $display("PROBE2 n=%0d rom_fsm=%b kmac_req_valid=%b kmac_req_last=%b kmac_rsp_ready=%b kmac_rsp_done=%b",
               pr_n,
               u_dut.top_earlgrey.u_rom_ctrl.gen_fsm_scramble_enabled.u_checker_fsm.state_q,
               u_dut.top_earlgrey.u_rom_ctrl.kmac_data_o.valid,
               u_dut.top_earlgrey.u_rom_ctrl.kmac_data_o.last,
               u_dut.top_earlgrey.u_rom_ctrl.kmac_data_i.ready,
               u_dut.top_earlgrey.u_rom_ctrl.kmac_data_i.done);
    if (pr_bound != 0 && pr_n == pr_bound) begin
      $display("PROBE bound reached");
      $finish;
    end
  end


  // v9-otboot probes (`+probe2`): value-change monitors (X included, first 30 changes each) of the reset/clock tree of the
  // X register files and of pwrmgr's slow FSM, plus snapshots of `u_dut.cnt` and the FSMs at fixed times.
  bit p2 = $test$plusargs("probe2");
  `define RM `TOP.u_rstmgr_aon
  `define PM `TOP.u_pwrmgr_aon
  `define MON(name, sig, lim = 30) \
    int mon_``name``_n = 0; \
    always @(sig) if (p2 && mon_``name``_n < lim) begin \
      mon_``name``_n++; \
      $display("MON %-14s t=%0t v=%b", `"name`", $time, sig); \
    end
  `MON(cnt,        u_dut.cnt)
  `MON(vcc_supp,   u_dut.vcc_supp)
  `MON(clk_aon,    u_dut.clk_aon, 12)
  `MON(aon_div_rst, u_dut.aon_div_rst_n)
  `MON(ast_aon_pok, u_dut.ast_pwst.aon_pok)
  `MON(ast_main_pok, u_dut.ast_pwst.main_pok)
  `MON(por_n_i,    `RM.por_n_i)
  `MON(rm_por_aon, `RM.rst_por_aon_n)
  `MON(rm_por_n,   `RM.rst_por_n)
  `MON(rm_rst_ni,  `RM.rst_ni)
  `MON(rm_rstpor_ni, `RM.rst_por_ni)
  `MON(rm_clk_i,   `RM.clk_i, 6)
  `MON(rm_clk_aon, `RM.clk_aon_i, 6)
  `MON(rm_lc_src,  `RM.rst_lc_src_n)
  `MON(rm_sys_src, `RM.rst_sys_src_n)
  `MON(pm_rst_slow, `PM.rst_slow_ni)
  `MON(pm_clk_slow, `PM.clk_slow_i, 6)
  `MON(pm_rst_ni,  `PM.rst_ni)
  `MON(pm_rst_lc,  `PM.rst_lc_ni)
  `MON(pm_rst_main, `PM.rst_main_ni)
  `MON(slow_state, `PM.u_slow_fsm.state_q)
  `MON(slow_state_d, `PM.u_slow_fsm.state_d)
  `MON(slow_req,   `PM.u_slow_fsm.req_pwrup_q)
  `MON(fast_state, `PM.u_fsm.state_q, 40)
  `MON(rmreg_por_qs, `RM.u_reg.reset_info_por_qs)
  `MON(pmreg_rstni, `PM.u_reg.rst_ni)
  `MON(pmreg_ctl,  `PM.u_reg.control_main_pd_n_qs)

  `MON(es_sm,      `TOP.u_entropy_src.u_entropy_src_core.es_main_sm_state, 60)
  `MON(csrng_sm,   `TOP.u_csrng.u_csrng_core.cs_main_sm_state, 60)
  `MON(edn0_sm,    `TOP.u_edn0.u_edn_core.edn_main_sm_state, 60)
  `MON(kdi_state,  `TOP.u_otp_ctrl.u_otp_ctrl_kdi.state_q, 60)
  `MON(otp_edn_req, `TOP.u_otp_ctrl.edn_o, 60)
  `MON(otp_edn_ack, `TOP.u_otp_ctrl.edn_i.edn_ack, 60)
  `MON(fl_otp_req, `TOP.u_flash_ctrl.otp_o, 60)
  `MON(fl_otp_rsp, `TOP.u_flash_ctrl.otp_i.addr_ack, 60)

  `define KDI `TOP.u_otp_ctrl.u_otp_ctrl_kdi
  `MON(kdi_en,     `KDI.kdi_en_i, 60)
  `MON(kdi_d,      `KDI.state_d, 60)
  `MON(kdi_rst,    `KDI.rst_ni, 60)
  `MON(kdi_clk,    `KDI.clk_i, 8)
  `MON(otp_done,   `TOP.u_otp_ctrl.pwr_otp_o, 60)
  `MON(otp_pwr_i,  `TOP.u_otp_ctrl.pwr_otp_i, 60)
  `MON(otp_clk,    `TOP.u_otp_ctrl.clk_i, 8)

  `define FC `TOP.u_flash_ctrl
  `MON(lcmgr_st,   `FC.u_flash_ctrl_lcmgr.state_q, 60)
  `MON(fc_busy,    `FC.flash_phy_busy, 60)
  `MON(fc_ibusy,   `FC.ctrl_init_busy, 60)
  `MON(fc_init,    `FC.u_flash_ctrl_lcmgr.initialized_o, 60)
  `MON(fc_seedcnt, `FC.u_flash_ctrl_lcmgr.seed_cnt_q, 60)
  `MON(lc_req, `FC.u_flash_ctrl_lcmgr.req_o, 40)
  `MON(lc_done, `FC.u_flash_ctrl_lcmgr.done_i, 40)
  `MON(lc_rvalid, `FC.u_flash_ctrl_lcmgr.rvalid_i, 40)
  `MON(lc_rdata, `FC.u_flash_ctrl_lcmgr.rdata_i, 40)
  `MON(lc_err, `FC.u_flash_ctrl_lcmgr.err_i, 40)
  `define SCR `TOP.u_otp_ctrl.u_otp_ctrl_scrmbl
  `MON(scr_state,  `SCR.state_q, 80)
  `MON(scr_cnt,    `SCR.cnt, 80)
  `MON(scr_valid,  `SCR.valid_q, 80)
  `MON(scr_cmd,    `SCR.cmd_i, 80)
  `MON(scr_vin,    `SCR.valid_i, 80)
  `MON(scr_ready,  `SCR.ready_o, 80)

  `MON(pc_cnt,     `SCR.u_prim_count.cnt_o, 80)
  `MON(pc_err,     `SCR.u_prim_count.err_o, 80)
  `MON(pc_clr,     `SCR.u_prim_count.clr_i, 80)
  `MON(pc_incr,    `SCR.u_prim_count.incr_en_i, 80)
  `MON(scr_clk,    `SCR.clk_i, 6)
  `MON(scr_rst,    `SCR.rst_ni, 40)
  `MON(scr_cnt_clr, `SCR.cnt_clr, 80)
  `MON(scr_cnt_en, `SCR.cnt_en, 80)
  `MON(scr_cnt_err, `SCR.cnt_err, 80)
  `MON(scr_idx,    `SCR.idx_state_q, 80)
  initial if (p2) begin
    $display("SNAP0 t=%0t cnt=%b clk_aon=%b", $time, u_dut.cnt, u_dut.clk_aon);
    #50  $display("SNAP50 t=%0t cnt=%b clk_aon=%b", $time, u_dut.cnt, u_dut.clk_aon);
    #450 $display("SNAP500 t=%0t cnt=%b clk_aon=%b", $time, u_dut.cnt, u_dut.clk_aon);
    #14500 $display("SNAP15000 t=%0t slow_state_q=%b slow_state_d=%b cause=%b pd_nq=%b req=%b ack=%b inval=%b rst_slow=%b rm_rst_ni=%b rm_por_aon=%b pmreg_rst=%b rmreg_rst=%b",
      $time, `PM.u_slow_fsm.state_q, `PM.u_slow_fsm.state_d, `PM.u_slow_fsm.cause_q, `PM.u_slow_fsm.pd_nq,
      `PM.u_slow_fsm.req_pwrup_q, `PM.u_slow_fsm.ack_pwrdn_q, `PM.u_slow_fsm.fsm_invalid_q,
      `PM.rst_slow_ni, `RM.rst_ni, `RM.rst_por_aon_n, `PM.u_reg.rst_ni, `RM.u_reg.rst_ni);
    #35000 $display("SNAP50000 t=%0t slow_state_q=%b slow_state_d=%b cause=%b pd_nq=%b req=%b ack=%b inval=%b rst_slow=%b rm_rst_ni=%b rm_por_aon=%b pmreg_rst=%b rmreg_rst=%b",
      $time, `PM.u_slow_fsm.state_q, `PM.u_slow_fsm.state_d, `PM.u_slow_fsm.cause_q, `PM.u_slow_fsm.pd_nq,
      `PM.u_slow_fsm.req_pwrup_q, `PM.u_slow_fsm.ack_pwrdn_q, `PM.u_slow_fsm.fsm_invalid_q,
      `PM.rst_slow_ni, `RM.rst_ni, `RM.rst_por_aon_n, `PM.u_reg.rst_ni, `RM.u_reg.rst_ni);
  end

  // loads that return X (the boot ROM reads reset_info and friends), and a pc trace after boot
  `define CORE `TOP.u_rv_core_ibex.u_core
  int xl_n = 0;
  logic [31:0] ld_addr;
  bit ld_pend = 0;
  longint unsigned p2_n = 0;
  always @(posedge clk_i) if (p2) begin
    p2_n <= p2_n + 1;
    if (`CORE.data_rvalid_i && ld_pend && $isunknown(`CORE.data_rdata_i) && xl_n < 60) begin
      xl_n++;
      $display("XLOAD t=%0t addr=%h rdata=%h pc_id=%h", $time, ld_addr, `CORE.data_rdata_i, `CORE.u_ibex_core.pc_id);
    end
    if (`CORE.data_rvalid_i) ld_pend <= 0;
    if (`CORE.data_req_o && `CORE.data_gnt_i) begin ld_pend <= !`CORE.data_we_o; ld_addr <= `CORE.data_addr_o; end
    if (p2_n >= 76500 && p2_n < 80000 && p2_n % 100 == 0)
      $display("PCTRACE n=%0d pc_if=%h pc_id=%h", p2_n, `CORE.u_ibex_core.pc_if, `CORE.u_ibex_core.pc_id);
  end

  // v9-otboot: after the first SW line, every data access (first 300) and 70 consecutive instruction words of the loop
  int mem_n = 0;
  logic [31:0] st_addr, st_pc, st_instr;
  bit rd_pend = 0;
  always @(posedge clk_i) if (p2 && p2_n >= 76500 && p2_n < 90000) begin
    if (`CORE.data_rvalid_i && rd_pend) begin
      $display("MEMR n=%0d addr=%h rdata=%h pc=%h instr=%h", p2_n, st_addr, `CORE.data_rdata_i, st_pc, st_instr);
      rd_pend <= 0;
    end
    if (`CORE.data_req_o && `CORE.data_gnt_i && mem_n < 300) begin
      mem_n++;
      st_addr <= `CORE.data_addr_o; st_pc <= `CORE.u_ibex_core.pc_id; st_instr <= `CORE.u_ibex_core.instr_rdata_id;
      if (`CORE.data_we_o) $display("MEMW n=%0d addr=%h wdata=%h be=%b pc=%h", p2_n, `CORE.data_addr_o, `CORE.data_wdata_o, `CORE.data_be_o, `CORE.u_ibex_core.pc_id);
      else rd_pend <= 1;
    end
    if (p2_n >= 78000 && p2_n < 78070)
      $display("LOOP n=%0d pc_id=%h instr_id=%h pc_if=%h mcycle=%h", p2_n, `CORE.u_ibex_core.pc_id, `CORE.u_ibex_core.instr_rdata_id,
               `CORE.u_ibex_core.pc_if, `CORE.u_ibex_core.cs_registers_i.mcycle_counter_i.counter_q);
  end

  // v9-otboot: flash power / regulator FSM (flash init waits for !flash_power_down && flash_power_ready)
  `define RG u_dut.u_ast.u_rglts_pdm_3p3v
  `define FB `TOP.u_flash_ctrl.u_eflash.u_flash.gen_generic.u_impl_generic.gen_prim_flash_banks[0].u_prim_flash_bank
  `MON(rgls_sm,    `RG.rgls_sm, 60)
  `MON(fla_pdm,    `RG.fla_pdm_h, 60)
  `MON(rgls_rst,   `RG.rgls_rst_h_n, 60)
  `MON(vcc_pok_h,  u_dut.u_ast.vcc_pok_h, 60)
  `MON(vcc_pok_i,  `RG.vcc_pok_h_i, 60)
  `MON(fl_down,    u_dut.flash_power_down_h, 60)
  `MON(fl_ready,   u_dut.flash_power_ready_h, 60)
  `MON(dly_cnt,    `RG.dly_cnt, 40)
  `MON(bank_st,    `FB.st_q, 60)
  `MON(bank_busy,  `FB.init_busy_o, 60)
  `MON(bank_init,  `FB.init_i, 60)
  `MON(lcmgr_st,   `TOP.u_flash_ctrl.u_flash_hw_if.state_q, 60)
  `MON(fl_initwip, `TOP.u_flash_ctrl.hw2reg.status.init_wip.d, 60)
  `MON(otp_keyreq, `TOP.u_flash_ctrl.u_flash_hw_if.otp_key_req_o, 60)
  `MON(otp_keyrsp, `TOP.u_flash_ctrl.u_flash_hw_if.otp_key_rsp_i.addr_ack, 60)

  // v9-otboot `+fi`: replay the boot ROM's entropy-complex enable and flash INIT from the testbench once otp_ctrl is done (forcing the
  // TL-UL request nets of the four peripherals), so that the stall can be studied 7e5 ticks earlier than the CPU gets there.
  bit fi_on = $test$plusargs("fi");
  tlul_pkg::tl_h2d_t fi_raw, fi_h2d;
  tlul_cmd_intg_gen u_fi_gen (.tl_i(fi_raw), .tl_o(fi_h2d));
  `define FITASK(name, req, rsp) \
    task automatic name(input bit we, input [31:0] addr, input [31:0] wdata); \
      @(negedge clk_i); \
      fi_raw = '0; fi_raw.a_valid = 1; fi_raw.a_opcode = we ? tlul_pkg::PutFullData : tlul_pkg::Get; fi_raw.a_size = 2; \
      fi_raw.a_address = addr; fi_raw.a_mask = 4'hf; fi_raw.a_data = wdata; fi_raw.d_ready = 1; \
      fi_raw.a_user.instr_type = prim_mubi_pkg::MuBi4False; \
      force req = fi_h2d; \
      forever begin #4; if (rsp.a_ready) begin @(negedge clk_i); break; end @(negedge clk_i); end \
      fi_raw.a_valid = 0; \
      while (!rsp.d_valid) @(negedge clk_i); \
      $display("FI %s %s addr=%h wdata=%h -> rdata=%h err=%b t=%0t", `"name`", we ? "WR" : "RD", addr, wdata, rsp.d_data, rsp.d_error, $time); \
      release req; \
    endtask
  `FITASK(fi_flash,   u_dut.top_earlgrey.flash_ctrl_core_tl_req, u_dut.top_earlgrey.flash_ctrl_core_tl_rsp)
  `FITASK(fi_es,      u_dut.top_earlgrey.entropy_src_tl_req,     u_dut.top_earlgrey.entropy_src_tl_rsp)
  `FITASK(fi_csrng,   u_dut.top_earlgrey.csrng_tl_req,           u_dut.top_earlgrey.csrng_tl_rsp)
  `FITASK(fi_edn0,    u_dut.top_earlgrey.edn0_tl_req,            u_dut.top_earlgrey.edn0_tl_rsp)
  initial if (fi_on) begin
    wait (`TOP.u_otp_ctrl.pwr_otp_o.otp_done === 1'b1);
    $display("FI start after otp_done t=%0t", $time);
    #2000;
    fi_es(1, 32'h41160024, 32'h02649999);
    fi_es(1, 32'h41160020, 32'h6);
    fi_csrng(1, 32'h41150014, 32'h9666);
    fi_edn0(1, 32'h41170014, 32'h9966);
    fi_flash(0, 32'h41000174, 0);
    fi_flash(1, 32'h41000018, 32'h1);
    repeat (400) begin
      #2000;
      fi_flash(0, 32'h41000174, 0);
    end
  end

  // v9-otboot `+fi2`: only the entropy complex (no OTP/flash): does the chip's AST rng -> entropy_src -> csrng -> edn0 chain deliver?
  bit fi2_on = $test$plusargs("fi2");
  int rngv_n = 0, esack_n = 0, ednack_n = 0;
  always @(posedge u_dut.u_ast.rng_val_o) rngv_n++;
  always @(posedge `TOP.csrng_entropy_src_hw_if_rsp.es_ack) esack_n++;
  always @(posedge `TOP.edn0_edn_rsp[2].edn_ack) ednack_n++;
  initial if (fi2_on) begin
    #30000;
    fi_es(1, 32'h41160024, 32'h02649999);
    fi_es(1, 32'h41160020, 32'h6);
    fi_csrng(1, 32'h41150014, 32'h9666);
    fi_edn0(1, 32'h41170014, 32'h9966);
    repeat (60) begin
      #5000;
      $display("FI2 t=%0t rng_en=%b rng_val_n=%0d rng_b=%b es_req=%b es_ack_n=%0d edn_ast_ack_n=%0d es_sm=%b cs_sm=%b edn0_sm=%b srate=%0d lfsr=%h",
        $time, u_dut.u_ast.rng_en_i, rngv_n, u_dut.u_ast.rng_b_o, `TOP.csrng_entropy_src_hw_if_req.es_req, esack_n, ednack_n,
        `TOP.u_entropy_src.u_entropy_src_core.es_main_sm_state, `TOP.u_csrng.u_csrng_core.cs_main_sm_state, `TOP.u_edn0.u_edn_core.edn_main_sm_state,
        u_dut.u_ast.u_rng.srate_value, u_dut.u_ast.u_rng.u_rng_lfsr.lfsr_q);
    end
  end

`include "__rtlmeter_top_include.vh"

endmodule // chip_sim_tb
