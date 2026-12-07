// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CUDIMM end to end under Carcilator: no RCD; the DDR5CKD01 clock driver (foreign ckd_dev, PLL single mode) supplies the DRAM clock, the host
// (two DDR5 reference controllers, rtl/ddr5_ref_ctrl) drives command / address and data directly to one x8 DRAM component per sub-channel.
// Bring-up: 1. SPD read, PMIC enable, PWR_GOOD, temperature (mod_sideband, scenario +SB_SCEN=MOD-CU:clean); 2. the CKD's PLL mode is written
// before the clock, DCK starts, the QCK outputs are unknown for tSTAB and follow afterwards (the output monitor judges that); 3. RESET_n
// released with CS_n low (tINIT3), the controllers initialise the DRAMs, traffic with every read checked.
// Output: `MOD CUDIMM: PASS|FAIL`, `MOD VIOLATION [..] <rule id>`, `DDR5 VIOLATIONS: <n>`, "MOD E2E DONE".
`timescale 1ps/1ps

module tb;
`include "ddr5_params.svh"
  parameter int NTXN = 200;
  parameter int SEEDA = 1;
  parameter int SEEDB = 2;
  parameter longint WATCH_US = 400000;

  localparam int HI = P_TCK_PS - P_TCK_PS / 2;
  localparam int LO = P_TCK_PS / 2;

  wire sb_done;
  wire [7:0] pmic_pins;
  mod_sideband sideband (.done(sb_done), .pmic_pins(pmic_pins));

  logic ck = 1'b0;
  initial begin
    wait (sb_done === 1'b1);
    #(HI);
    forever begin ck = 1; #(HI); ck = 0; #(LO); end
  end

  // ---------------------------------------------------------------- the clock driver
  logic dck_en = 1'b0, drst_n = 1'b0, chk = 1'b0;
  logic [31:0] sb_seq = 32'd0;
  logic [7:0] sb_rw = 8'd0, sb_op = 8'd0;
  wire dck = ck & dck_en;
  wire [3:0] q_val, q_unk, qck;
  wire [31:0] mviol;
  genvar gi;
  generate for (gi = 0; gi < 4; gi = gi + 1) begin : g_q
    assign qck[gi] = q_unk[gi] ? 1'bx : q_val[gi];
  end endgenerate
  ckd_dev #(.TCK_PS(P_TCK_PS)) ckd (.dck0a(dck), .dck1a(1'b0), .dck0b(1'b0), .dck1b(1'b0), .drst_n(drst_n), .sb_seq(sb_seq), .sb_rw(sb_rw), .sb_op(sb_op),
                                    .q_val(q_val), .q_unk(q_unk));
  ckd_mon ckdmon (.dck0a(dck), .dck1a(1'b0), .dck0b(1'b0), .dck1b(1'b0), .drst_n(drst_n), .sb_seq(sb_seq), .sb_rw(sb_rw), .sb_op(sb_op),
                  .qck(qck), .chk(chk), .viol(mviol));
  // judge every 1000 clocks with every signal settled (the monitor only evaluates on a toggle of chk)
  always @(posedge ck) begin #(P_TCK_PS / 8); chk = ~chk; end

  // ---------------------------------------------------------------- sub-channels
  int sreq_a, sreq_b;
  int sync_go = 0;
  logic reset_n_dram = 1'b0, cs_force_low = 1'b1;
  wire done_a, done_b;
  int rd_a, wr_a, fail_a, ref_a, rd_b, wr_b, fail_b, ref_b;
  // DRAM A is clocked by QCK0_A, DRAM B by QCK0_B (in single PLL mode both follow DCK0_A)
  mod_chan_cu #(.CH(0), .SEED(SEEDA), .NTXN(NTXN)) cha (.ck(ck), .qck(qck[0]), .reset_n_dram(reset_n_dram), .cs_force_low(cs_force_low),
    .sync_req(sreq_a), .sync_go(sync_go), .done(done_a), .n_reads(rd_a), .n_writes(wr_a), .n_fail(fail_a), .n_refs(ref_a));
  mod_chan_cu #(.CH(1), .SEED(SEEDB), .NTXN(NTXN)) chb (.ck(ck), .qck(qck[2]), .reset_n_dram(reset_n_dram), .cs_force_low(cs_force_low),
    .sync_req(sreq_b), .sync_go(sync_go), .done(done_b), .n_reads(rd_b), .n_writes(wr_b), .n_fail(fail_b), .n_refs(ref_b));

  task automatic cyc(input int n);
    repeat (n) @(posedge ck);
  endtask
  initial begin
    wait (sb_done === 1'b1);
    cyc(8);
    drst_n = 1'b1;
    cyc(8);
    #(P_TCK_PS / 4);
    sb_rw = 8'h00; sb_op = 8'h01; sb_seq = sb_seq + 1;   // RW00[1:0] = 01: single PLL, written before the clock
    cyc(4);
    @(negedge ck);
    dck_en = 1'b1;
    #(8000000);                                           // the PLL settles (tSTAB 5 us)
    reset_n_dram = 1'b1;                                  // RESET_n released with CS_n low
    #(6000000);                                           // tINIT3
    cs_force_low = 1'b0;
    cyc(40);
    sync_go = 1;
    wait (sreq_a == 2 && sreq_b == 2);
    sync_go = 2;
  end

  logic finished = 1'b0;
  always @(posedge ck) if (done_a && done_b && !finished) begin
    finished = 1'b1;
    if (fail_a == 0 && fail_b == 0 && rd_a > 0 && rd_b > 0)
      $display("MOD CUDIMM: PASS (A: %0d reads checked, %0d writes, %0d refreshes; B: %0d reads checked, %0d writes, %0d refreshes)", rd_a, wr_a, ref_a, rd_b, wr_b, ref_b);
    else
      $display("MOD CUDIMM: FAIL (A: %0d reads, %0d failures; B: %0d reads, %0d failures)", rd_a, fail_a, rd_b, fail_b);
    #(2000000);
    $display("MOD E2E DONE ckd violations=%0d", mviol);
    $finish;
  end

  initial begin
    #(WATCH_US * 1000000);
    $display("MOD E2E FAIL: watchdog (%0d us) done = %b %b", WATCH_US, done_a, done_b);
    $finish;
  end
endmodule
