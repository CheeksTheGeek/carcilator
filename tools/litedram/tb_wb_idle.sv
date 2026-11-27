// Smoke bench for the generated LiteDRAM core (x16 USP, CPU-less): clock it, release reset, leave every DDR4 pin
// connected to plain nets (no DRAM model), idle the user ports, and issue one Wishbone CSR read/write pair.
`timescale 1ns / 1ps
module tb;
  reg clk = 0, rst = 1;
  always #5 clk = ~clk;               // 100 MHz input clock (core PLL makes sys 200 MHz, DDR CK 800 MHz)

  wire [13:0] a; wire act_n, cas_n, ras_n, we_n, cke, ck_n, ck_t, cs_n, odt, reset_n, bg;
  wire [1:0] ba, dm; wire [15:0] dq; wire [1:0] dqs_n, dqs_p;
  wire init_done, init_error, pll_locked, user_clk, user_rst;

  reg         wb_cyc = 0, wb_stb = 0, wb_we = 0;
  reg  [29:0] wb_adr = 0;
  reg  [31:0] wb_dat_w = 0;
  wire [31:0] wb_dat_r; wire wb_ack, wb_err;

  glbl glbl();                        // Xilinx global GSR/GTS; instantiated here so `glbl.GSR` resolves upward

  litedram_core dut (
    .clk(clk), .rst(rst),
    .ddram_a(a), .ddram_act_n(act_n), .ddram_ba(ba), .ddram_bg(bg), .ddram_cas_n(cas_n), .ddram_cke(cke),
    .ddram_clk_n(ck_n), .ddram_clk_p(ck_t), .ddram_cs_n(cs_n), .ddram_dm(dm), .ddram_dq(dq),
    .ddram_dqs_n(dqs_n), .ddram_dqs_p(dqs_p), .ddram_odt(odt), .ddram_ras_n(ras_n), .ddram_reset_n(reset_n),
    .ddram_we_n(we_n),
    .init_done(init_done), .init_error(init_error), .pll_locked(pll_locked), .user_clk(user_clk), .user_rst(user_rst),
    .user_port_axi_0_araddr(30'd0), .user_port_axi_0_arburst(2'd0), .user_port_axi_0_arid(4'd0),
    .user_port_axi_0_arlen(8'd0), .user_port_axi_0_arsize(3'd0), .user_port_axi_0_arvalid(1'b0),
    .user_port_axi_0_awaddr(30'd0), .user_port_axi_0_awburst(2'd0), .user_port_axi_0_awid(4'd0),
    .user_port_axi_0_awlen(8'd0), .user_port_axi_0_awsize(3'd0), .user_port_axi_0_awvalid(1'b0),
    .user_port_axi_0_bready(1'b0), .user_port_axi_0_rready(1'b0),
    .user_port_axi_0_wdata(128'd0), .user_port_axi_0_wlast(1'b0), .user_port_axi_0_wstrb(16'd0),
    .user_port_axi_0_wvalid(1'b0),
    .user_port_native_0_cmd_addr(26'd0), .user_port_native_0_cmd_valid(1'b0), .user_port_native_0_cmd_we(1'b0),
    .user_port_native_0_rdata_ready(1'b0), .user_port_native_0_wdata_data(128'd0),
    .user_port_native_0_wdata_valid(1'b0), .user_port_native_0_wdata_we(16'd0),
    .wb_ctrl_adr(wb_adr), .wb_ctrl_bte(2'd0), .wb_ctrl_cti(3'd0), .wb_ctrl_cyc(wb_cyc), .wb_ctrl_dat_w(wb_dat_w),
    .wb_ctrl_sel(4'hf), .wb_ctrl_stb(wb_stb), .wb_ctrl_we(wb_we), .wb_ctrl_ack(wb_ack), .wb_ctrl_dat_r(wb_dat_r),
    .wb_ctrl_err(wb_err)
  );

  // Wishbone word access on the CSR bus: byte address / 4 on adr[29:0].
  task wb_write(input [31:0] byteaddr, input [31:0] d);
    begin
      @(posedge user_clk); wb_adr <= byteaddr[31:2]; wb_dat_w <= d; wb_we <= 1; wb_cyc <= 1; wb_stb <= 1;
      @(posedge user_clk); while (!wb_ack) @(posedge user_clk);
      wb_cyc <= 0; wb_stb <= 0; wb_we <= 0;
    end
  endtask
  task wb_read(input [31:0] byteaddr, output [31:0] d);
    begin
      @(posedge user_clk); wb_adr <= byteaddr[31:2]; wb_we <= 0; wb_cyc <= 1; wb_stb <= 1;
      @(posedge user_clk); while (!wb_ack) @(posedge user_clk);
      d = wb_dat_r; wb_cyc <= 0; wb_stb <= 0;
    end
  endtask

  reg [31:0] v;
  integer n_sys = 0, n_sys4x = 0, n_user = 0;
  always @(posedge dut.sys_clk) n_sys = n_sys + 1;
  always @(posedge dut.sys4x_clk) n_sys4x = n_sys4x + 1;
  always @(posedge user_clk) n_user = n_user + 1;
  initial begin                         // progress heartbeat so a stuck bench is diagnosable
    repeat (14) begin #1000;
      $display("[%0t] hb: pll_locked=%b por_done=%b sys=%0d sys4x=%0d user=%0d", $time, pll_locked, dut.main_por_done, n_sys, n_sys4x, n_user);
    end
  end
  initial begin
    #200 rst = 0;
    wait (pll_locked);
    $display("[%0t] pll_locked=1 reset_n=%b cke=%b", $time, reset_n, cke);
    wb_write(32'h0000_0800, 32'd1);     // ddrphy_rst
    wb_write(32'h0000_0800, 32'd0);
    wb_read (32'h0000_0808, v);         // ddrphy_half_sys8x_taps
    $display("[%0t] half_sys8x_taps=%0d", $time, v);
    wb_read (32'h0000_0000, v);         // ddrctrl_init_done
    $display("[%0t] init_done csr=%0d", $time, v);
    #11000;
    $display("[%0t] done: ck=%b/%b cs_n=%b", $time, ck_t, ck_n, cs_n);
    $finish;
  end
  initial begin #200_000; $display("TIMEOUT pll_locked=%b sys=%0d sys4x=%0d", pll_locked, n_sys, n_sys4x); $finish; end
endmodule
