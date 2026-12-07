// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-I2C testbench: scripted controller model(s) -> wired-AND bus <- target (the RTL register block, or a model target: register
// block / 24Cxx EEPROM) + bus monitor (the UM10204 checker). Everything is selected by parameters (-G at build time) and plusargs:
//   CTRL=1           the controller is the RTL i2c_ctrl_eeprom.sv (page write, ACK polling, sequential read against the model EEPROM TGT 2 / 3);
//                    its +FAULT=n: 1 no polling, 2 corrupted data byte, 3 tSU;STO, 4 tBUF, 5 tHD;STA, 6 tSU;STA, 7 tLOW, 8 tHIGH too short
//   +FAULT=n         RTL fault (i2c_target_regs.sv): 1 NACK on a data byte, 2 corrupted read, 3 acknowledge driven 1 us late,
//                    4 (Hs-mode) acknowledge 80 ns late, 5 acknowledges the Hs controller code
//   +I2C_FAULT=name  controller timing fault (periph_carc::i2c): tlow thigh thdsta tsusta tsusto tbuf tsudat; Hs: hsratio hscode2 hsstay
//   +I2C_SEED=n +I2C_N=n
// Output: "I2C E2E PASS" or "I2C E2E FAIL ..." (a controller scoreboard mismatch, a checker violation, or the watchdog).
`timescale 1ps/1ps

module tb;
  parameter int MODE = 1;            // 0 Standard, 1 Fast, 2 Fast-mode Plus
  parameter int HZ = 400000;
  parameter int TGT = 0;             // 0 RTL register block, 1 model register block, 2 model 24C02 EEPROM, 3 model 24C256
  parameter int NCTRL = 1;           // 1 or 2 controllers
  parameter int SCRIPT = 0;          // 0 register block traffic, 1 EEPROM
  parameter int N = 40;
  parameter int GC = 0;
  parameter int STRETCH_CYC = 0;     // RTL clock stretch, clk cycles
  parameter longint STRETCH_PS = 0;  // model target clock stretch
  parameter longint SDA_DELAY_PS = 0;
  parameter longint WATCH_US = 60000;
  parameter int ADDR = 8'h2A;
  parameter int CTRL = 0;            // 0 foreign controller model (scripted), 1 the RTL EEPROM controller i2c_ctrl_eeprom.sv (TGT 2 or 3: model EEPROM)
  parameter int HS = 0;              // 0 none, 1 Hs-mode 100 pF (3.4 MHz), 2 Hs-mode 400 pF (1.7 MHz): every second transaction S code A Sr ... P

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz
  logic rst_n = 1'b0;
  initial begin
    #200000 rst_n = 1'b1;
  end

  wire c0_scl_lo, c0_sda_lo, c1_scl_lo, c1_sda_lo, r_scl_lo, r_sda_lo, m_scl_lo, m_sda_lo;
  wire scl = ~(c0_scl_lo | c1_scl_lo | r_scl_lo | m_scl_lo);
  wire sda = ~(c0_sda_lo | c1_sda_lo | r_sda_lo | m_sda_lo);

  wire done0, fail0, done1, fail1, hs_o;
  wire [31:0] viol;

  // plusarg fault for the RTL
  logic [3:0] fault;
  integer fv;
  initial begin
    fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[3:0];
  end

  localparam int TADDR = (TGT >= 2) ? 8'h50 : ADDR;

  if (CTRL == 1) begin : g_rctrl
    i2c_ctrl_eeprom #(.DEV(TADDR[6:0]), .ADDR_BYTES(TGT == 3 ? 2 : 1), .PAGE(TGT == 3 ? 64 : 8), .ABITS(TGT == 3 ? 10 : 8), .N(N), .SEED(1)) ctrl0 (
      .clk(clk), .rst_n(rst_n), .scl_i(scl), .sda_i(sda), .scl_lo(c0_scl_lo), .sda_lo(c0_sda_lo), .done(done0), .fail(fail0), .fault(fault));
  end else begin : g_fctrl
    periph_i2c_ctrl #(.MODE(MODE), .HZ(HZ), .SCRIPT(SCRIPT), .N(N), .SEED(1), .ADDR(TADDR), .REG_LO(NCTRL > 1 ? 2 : 0),
                      .REG_HI(NCTRL > 1 ? 7 : 15), .GC(NCTRL > 1 ? 0 : GC), .BIG(TGT == 3), .HS(HS), .START_PS(2000000), .WAKE_PS(10000))
      ctrl0 (.wake(clk), .scl(scl), .sda(sda), .scl_lo(c0_scl_lo), .sda_lo(c0_sda_lo), .done(done0), .fail(fail0));
  end

  if (NCTRL > 1) begin : g_c1
    periph_i2c_ctrl #(.MODE(MODE), .HZ(HZ), .SCRIPT(SCRIPT), .N(N), .SEED(7), .ADDR(TADDR), .REG_LO(8), .REG_HI(15), .GC(0), .HS(HS), .HSBASE(4),
                      .START_PS(2000000), .WAKE_PS(10000))
      ctrl1 (.wake(clk), .scl(scl), .sda(sda), .scl_lo(c1_scl_lo), .sda_lo(c1_sda_lo), .done(done1), .fail(fail1));
  end else begin : g_nc1
    assign c1_scl_lo = 1'b0;
    assign c1_sda_lo = 1'b0;
    assign done1 = 1'b1;
    assign fail1 = 1'b0;
  end

  if (TGT == 0) begin : g_rtl
    i2c_target_regs #(.ADDR(ADDR[6:0]), .STRETCH_CYC(STRETCH_CYC), .GC_EN(1'b1)) dut (
      .clk(clk), .rst_n(rst_n), .scl_i(scl), .sda_i(sda), .scl_lo(r_scl_lo), .sda_lo(r_sda_lo), .hs_o(hs_o), .fault(fault));
    assign m_scl_lo = 1'b0;
    assign m_sda_lo = 1'b0;
  end else begin : g_model
    periph_i2c_tgt #(.KIND(TGT == 1 ? 0 : TGT == 2 ? 1 : 2), .ADDR(TADDR), .STRETCH_PS(STRETCH_PS), .SDA_DELAY_PS(SDA_DELAY_PS),
                     .GC(GC), .TWC_PS(200000000), .WAKE_PS(10000))
      tgt (.wake(clk), .scl(scl), .sda(sda), .scl_lo(m_scl_lo), .sda_lo(m_sda_lo));
    assign r_scl_lo = 1'b0;
    assign r_sda_lo = 1'b0;
  end

  periph_i2c_mon #(.MODE(MODE), .HS(HS), .WAKE_PS(10000)) mon (.wake(clk), .scl(scl), .sda(sda), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("I2C E2E FAIL: watchdog (%0d us) done0=%b done1=%b viol=%0d", WATCH_US, done0, done1, viol);
    $finish;
  end

  always @(posedge clk) begin
    if (done0 && done1) begin
      #2000000;
      if (!fail0 && !fail1 && viol == 0) $display("I2C E2E PASS");
      else if (fail0 || fail1) $display("I2C E2E FAIL [tb]: scoreboard fail0=%b fail1=%b checker violations=%0d", fail0, fail1, viol);
      else $display("I2C E2E FAIL: checker violations=%0d", viol);
      $finish;
    end
  end
endmodule
