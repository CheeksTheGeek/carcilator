// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-RVDBG testbench: the JTAG debugger host (foreign module, the Rust debugger driving the periph JTAG driver) -> rv_dtm (JTAG DTM)
// -> rv_dm (Debug Module + 2 rv_hart_stub + RAM), with the rule monitor on the JTAG pins and the DM's DMI / probe / event pins.
//   +RV_SCRIPT=name   full (default) basic errors run harts registers busy h1 h2 h3 h4 r3 dtm bypass
//   +FAULT=n          RTL fault of rv_dm / rv_hart_stub (list in rv_dm.sv)
//   +DTM_FAULT=n      RTL fault of rv_dtm (list in rv_dtm.sv)
// Parameters: CMD_LAT / SB_LAT (clocks of an abstract command / bus access: 3000 makes "busy" observable, scripts h3 and busy),
//   DMI_LAT / DTM_IDLE (DM clocks the DTM waits before issuing a request to the DM, and the dtmcs.idle it advertises: DMI_LAT = 25 makes
//   a back-to-back dmi scan answer busy), PBS (program buffer words), AUTH_KEY (non-zero: the DM is locked until the key is written to
//   authdata), CMD_LIMIT_PS (the checker's limit for a command to stay busy).
// Output: "RVDBG E2E PASS" or "RVDBG E2E FAIL ..." (and one "RVDBG VIOLATION [..] <rule id> ..." line per rule violation).
`timescale 1ps/1ps

module tb;
  parameter int CMD_LAT = 2;
  parameter int SB_LAT = 2;
  parameter longint HALF_PS = 50000;
  parameter longint WATCH_US = 60000;
  parameter int DMI_LAT = 0;
  parameter int DTM_IDLE = 1;
  parameter int PBS = 0;
  parameter longint AUTH_KEY = 0;
  parameter longint CMD_LIMIT_PS = 5000000000;
  localparam int NH = 2;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz DM clock and wake clock
  // a real falling edge of rst_n (the asynchronous resets of both clock domains trigger on it)
  logic rst_n = 1'b1;
  initial begin
    #1000 rst_n = 1'b0;
    #299000 rst_n = 1'b1;
  end

  wire tck, tms, tdi, drv_trst_n, done, fail, tdo, tdo_oe;
  wire trst_n = drv_trst_n & rst_n;
  wire [31:0] viol;

  logic [5:0] fault;
  logic [3:0] dtm_fault;
  integer fv;
  initial begin
    fault = 6'd0;
    dtm_fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[5:0];
    if ($value$plusargs("DTM_FAULT=%d", fv)) dtm_fault = fv[3:0];
  end

  rvdbg_host #(.HALF_PS(HALF_PS), .START_PS(3000000), .WAKE_PS(10000), .AUTH_KEY(AUTH_KEY)) host
    (.wake(clk), .tdo(tdo), .tck(tck), .tms(tms), .tdi(tdi), .trst_n(drv_trst_n), .done(done), .fail(fail));

  wire dmi_valid, dmi_write;
  wire [6:0] dmi_addr;
  wire [31:0] dmi_wdata, dmi_rdata;
  rv_dtm #(.ABITS(7), .IDLE(DTM_IDLE), .DMI_LAT(DMI_LAT)) dtm
    (.tck(tck), .tms(tms), .tdi(tdi), .trst_n(trst_n), .tdo(tdo), .tdo_oe(tdo_oe), .clk(clk), .rst_n(rst_n),
     .dmi_valid(dmi_valid), .dmi_write(dmi_write), .dmi_addr(dmi_addr), .dmi_wdata(dmi_wdata), .dmi_rdata(dmi_rdata), .fault(dtm_fault));

  wire p_cmd_busy, p_sb_busy, p_sbbusyerror, p_hasel, p_dmactive, p_authenticated, sb_ev, sb_ev_write, sb_ev_ok;
  wire [31:0] p_cmd_starts, p_sb_accesses, p_sbaddr, sb_ev_addr, sb_ev_data;
  wire [2:0] p_cmderr, p_sberror;
  wire [NH-1:0] p_halted, p_resumeack, p_havereset, p_available, p_hamask, ev_halt, ev_resume;
  wire [19:0] p_hartsel;
  wire [NH*3-1:0] h_reason;
  wire [NH*32-1:0] h_dcsr, h_dpc, h_pc, h_instret;
  wire [3:0] sb_ev_size;

  rv_dm #(.NH(NH), .HSL(2), .CMD_LAT(CMD_LAT), .SB_LAT(SB_LAT), .PBS(PBS), .AUTH_KEY(32'(AUTH_KEY))) dm
    (.clk(clk), .rst_n(rst_n), .dmi_valid(dmi_valid), .dmi_write(dmi_write), .dmi_addr(dmi_addr), .dmi_wdata(dmi_wdata), .dmi_rdata(dmi_rdata),
     .fault(fault), .p_cmd_busy(p_cmd_busy), .p_cmd_starts(p_cmd_starts), .p_sb_busy(p_sb_busy), .p_sb_accesses(p_sb_accesses),
     .p_cmderr(p_cmderr), .p_sberror(p_sberror), .p_sbbusyerror(p_sbbusyerror), .p_sbaddr(p_sbaddr), .p_halted(p_halted),
     .p_resumeack(p_resumeack), .p_havereset(p_havereset), .p_available(p_available), .p_hartsel(p_hartsel), .p_hasel(p_hasel),
     .p_hamask(p_hamask), .p_dmactive(p_dmactive), .p_authenticated(p_authenticated), .ev_halt(ev_halt), .ev_resume(ev_resume),
     .h_reason(h_reason), .h_dcsr(h_dcsr),
     .h_dpc(h_dpc), .h_pc(h_pc), .h_instret(h_instret), .sb_ev(sb_ev), .sb_ev_write(sb_ev_write), .sb_ev_ok(sb_ev_ok),
     .sb_ev_addr(sb_ev_addr), .sb_ev_data(sb_ev_data), .sb_ev_size(sb_ev_size));

  rvdbg_monitor #(.NH(NH), .RESP_LIMIT_PS(100000000), .CMD_LIMIT_PS(CMD_LIMIT_PS)) mon
    (.clk(clk), .rst_n(rst_n), .tck(tck), .tms(tms), .tdi(tdi), .tdo(tdo), .dmi_valid(dmi_valid), .dmi_write(dmi_write), .dmi_addr(dmi_addr),
     .dmi_wdata(dmi_wdata), .dmi_rdata(dmi_rdata), .p_cmd_busy(p_cmd_busy), .p_cmd_starts(p_cmd_starts), .p_sb_busy(p_sb_busy),
     .p_sb_accesses(p_sb_accesses), .p_cmderr(p_cmderr), .p_sberror(p_sberror), .p_sbbusyerror(p_sbbusyerror), .p_sbaddr(p_sbaddr),
     .p_halted(p_halted), .p_resumeack(p_resumeack), .p_havereset(p_havereset), .p_available(p_available), .p_hartsel(p_hartsel),
     .p_hasel(p_hasel), .p_hamask(p_hamask), .p_dmactive(p_dmactive), .p_authenticated(p_authenticated), .ev_halt(ev_halt), .ev_resume(ev_resume), .h_reason(h_reason),
     .h_dcsr(h_dcsr), .h_dpc(h_dpc), .h_pc(h_pc), .h_instret(h_instret), .sb_ev(sb_ev), .sb_ev_write(sb_ev_write), .sb_ev_ok(sb_ev_ok),
     .sb_ev_addr(sb_ev_addr), .sb_ev_data(sb_ev_data), .sb_ev_size(sb_ev_size), .viol(viol));

  // +RV_TRACE: one line per DMI access (debug aid)
  logic trace = 1'b0;
  initial if ($test$plusargs("RV_TRACE")) trace = 1'b1;
  always @(posedge clk) if (trace && dmi_valid) $display("DMI t=%0t %s addr=%02h wdata=%08h rdata=%08h", $time, dmi_write ? "W" : "R", dmi_addr, dmi_wdata, dmi_rdata);

  always @(dtm.req_tgl or dtm.ack_tgl or dtm.rq_s2 or dtm.sticky) if (trace) $display("DTM t=%0t req_tgl=%b ack_tgl=%b rq_s2=%b rq_seen=%b sticky=%0d ir=%h", $time, dtm.req_tgl, dtm.ack_tgl, dtm.rq_s2, dtm.rq_seen, dtm.sticky, dtm.ir);

  initial begin
    #(WATCH_US * 1000000);
    $display("RVDBG E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge clk) begin
    if (done) begin
      #2000000;
      if (!fail && viol == 0) $display("RVDBG E2E PASS");
      else $display("RVDBG E2E FAIL: scoreboard fail=%b checker violations=%0d", fail, viol);
      $finish;
    end
  end
endmodule
