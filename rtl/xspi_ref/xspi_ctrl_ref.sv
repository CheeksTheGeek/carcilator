// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Independent SystemVerilog xSPI controller reference (written from JESD251D, JESD251-1.01 and JESD216H, not from the Rust model).
// It drives a fixed self-checking program against the flash model: 1S ID / SFDP / erase / program / read, switch to 8D-8D-8D
// (WREN + 72h address 0 data 02h, JESD216H 6.4.22 "8S-8S-8S enable x_x1xxb"), 8D SFDP / Read Fast / program / erase with status polling,
// Enter default protocol mode (FFh), and the ID read back in 1S.
//
// Timing (period T = PERIOD_PS): CK HIGH = LOW = T/2; IO changes T/4 after a sampling edge (setup = hold = T/4 in DDR); CS# to CK and CK to
// CS# gaps = 0.8 T (tCKLCSL, tCSLCKH, tCKLCSH, tCSHCKH of every grade, JESD251D Table 25); read data is taken T/4 after a DS edge.
`timescale 1ps/1ps

module xspi_ctrl_ref #(
  parameter int PERIOD_PS = 5000
) (
  input  logic [7:0] io_i,
  input  logic       ds_i,
  output logic       cs_n,
  output logic       ck,
  output logic [7:0] io_o,
  output logic [7:0] io_oe,
  output logic       ds_o,
  output logic       ds_oe,
  output logic       xfer,
  output logic       done,
  output logic       fail
);
  localparam int H = PERIOD_PS / 2;
  localparam int Q = PERIOD_PS / 4;
  localparam int CSG = PERIOD_PS * 4 / 5;

  // +FAULT=n: 1 IO hold 400 ps (XSPI-D2), 2 wrong command extension (XSPI-P1), 3 CK 125 ps early after CS# (XSPI-S2), 4 CS# 125 ps early after CK (XSPI-S3)
  integer fault;
  initial begin fault = 0; void'($value$plusargs("FAULT=%d", fault)); end

  initial begin
    cs_n = 1'b1; ck = 1'b0; io_o = 8'h00; io_oe = 8'h00; ds_o = 1'b0; ds_oe = 1'b0; xfer = 1'b0; done = 1'b0; fail = 1'b0;
  end

  // ---- read capture: one byte per DS edge, T/4 after the edge (8D); 1S reads sample IO1 at the rising CK edge
  logic [7:0] rbuf [0:63];
  integer rn;
  logic cap_en;
  initial begin rn = 0; cap_en = 1'b0; end
  always @(ds_i) begin
    if (cap_en) begin
      #(Q);
      rbuf[rn] = io_i;
      rn = rn + 1;
    end
  end

  integer errors;
  initial errors = 0;
  task automatic expect_eq(input string what, input integer got, input integer want);
    if (got !== want) begin
      errors = errors + 1;
      $display("XSPI CTRL_REF mismatch: %s got %0h want %0h", what, got, want);
    end
  endtask

  // ---- transaction framing
  logic rd_txn;                                      // the running transaction has a data-in phase (the target drives DS)
  initial rd_txn = 1'b0;
  task automatic txn_begin();
    rd_txn = 1'b0;
    cs_n = 1'b0;
    #(CSG - Q - (fault == 3 ? 125 : 0));            // now at (first rising edge - T/4)
  endtask
  task automatic txn_end();
    // fault 4: 125 ps short, only in a transaction without read data (a read has DS falling with CK: the same edge would also break tDSLCSH)
    #(CSG - Q - (fault == 4 && !rd_txn ? 125 : 0));  // last falling edge + CSG
    cs_n = 1'b1;
    io_oe = 8'h00;
    #(CSG);
  endtask

  // ---- 1S: one bit per CK cycle, MSB first, IO0 out / IO1 in
  task automatic bit1s(input logic b, input logic drv, output logic rb);
    io_o[0] = b;
    io_oe = drv ? 8'h01 : 8'h00;
    #(Q); ck = 1'b1; rb = io_i[1];
    #(Q);
    #(Q); ck = 1'b0;
    #(Q);
  endtask
  task automatic send1s(input logic [7:0] v);
    logic r;
    for (int i = 7; i >= 0; i--) bit1s(v[i], 1'b1, r);
  endtask
  task automatic dummy1s(input int n);
    logic r;
    for (int i = 0; i < n; i++) bit1s(1'b0, 1'b0, r);
  endtask
  task automatic read1s(input int n);
    logic r;
    logic [7:0] v;
    rn = 0; rd_txn = 1'b1;
    for (int b = 0; b < n; b++) begin
      for (int i = 7; i >= 0; i--) begin bit1s(1'b0, 1'b0, r); v[i] = r; end
      rbuf[rn] = v; rn = rn + 1;
    end
  endtask
  task automatic addr1s(input logic [31:0] a, input int nb);
    for (int i = nb - 1; i >= 0; i--) send1s(a[8*i +: 8]);
  endtask

  // ---- 8D: one byte per CK edge (rising edge then falling edge of a cycle)
  task automatic cyc8(input logic [7:0] b0, input logic [7:0] b1, input logic drv);
    io_o = b0;
    io_oe = drv ? 8'hFF : 8'h00;
    #(Q); ck = 1'b1;
    if (fault == 1) begin #(400); if (drv) io_o = b1; #(Q - 400); end
    else begin #(Q); if (drv) io_o = b1; end
    #(Q); ck = 1'b0;
    #(Q);
  endtask
  task automatic cmd8(input logic [7:0] c);
    cyc8(c, (fault == 2) ? (~c ^ 8'h01) : ~c, 1'b1);        // command and its inverted extension (SFDP DWORD 18 bits 30:29 = 01b)
  endtask
  task automatic addr8(input logic [31:0] a);
    cyc8(a[31:24], a[23:16], 1'b1);
    cyc8(a[15:8], a[7:0], 1'b1);
  endtask
  task automatic dummy8(input int n);
    for (int i = 0; i < n; i++) cyc8(8'h00, 8'h00, 1'b0);
  endtask
  task automatic read8(input int nbytes);
    rn = 0; cap_en = 1'b1; rd_txn = 1'b1;
    for (int i = 0; i < nbytes / 2; i++) cyc8(8'h00, 8'h00, 1'b0);
    cap_en = 1'b0;
  endtask

  // ---- scripted transactions
  logic [7:0] sr;
  task automatic wren1s();  txn_begin(); send1s(8'h06); txn_end(); endtask
  task automatic wren8();   txn_begin(); cmd8(8'h06); txn_end(); endtask
  task automatic poll1s();
    sr = 8'h01;
    while (sr[0]) begin
      txn_begin(); send1s(8'h05); read1s(1); txn_end();
      sr = rbuf[0];
      if (sr[0]) #(200000000);
    end
  endtask
  task automatic poll8();
    sr = 8'h01;
    while (sr[0]) begin
      txn_begin(); cmd8(8'h05); addr8(32'h0); dummy8(8); read8(2); txn_end();
      sr = rbuf[0];
      if (sr[0]) #(200000000);
    end
  endtask

  initial begin : prog
    logic [7:0] d [0:7];
    #(2000000);
    // 1S: JEDEC ID
    txn_begin(); send1s(8'h9F); read1s(3); txn_end();
    expect_eq("1S id0", rbuf[0], 8'hEF); expect_eq("1S id1", rbuf[1], 8'h40); expect_eq("1S id2", rbuf[2], 8'h14);
    // 1S: Read SFDP (5Ah, 3-byte address, 8 wait cycles): signature, revision
    txn_begin(); send1s(8'h5A); addr1s(32'h0, 3); dummy1s(8); read1s(16); txn_end();
    expect_eq("sfdp S", rbuf[0], "S"); expect_eq("sfdp F", rbuf[1], "F"); expect_eq("sfdp D", rbuf[2], "D"); expect_eq("sfdp P", rbuf[3], "P");
    expect_eq("sfdp minor", rbuf[4], 8'h0C); expect_eq("sfdp major", rbuf[5], 8'h01);
    // 1S: erase 4 KB at 0, program 8 bytes at 0x10, read back with 03h
    wren1s(); txn_begin(); send1s(8'h20); addr1s(32'h0, 3); txn_end(); poll1s();
    wren1s(); txn_begin(); send1s(8'h02); addr1s(32'h10, 3);
    for (int i = 0; i < 8; i++) send1s(8'h11 * (i + 1)); txn_end(); poll1s();
    txn_begin(); send1s(8'h03); addr1s(32'h0E, 3); read1s(12); txn_end();
    expect_eq("03 ff", rbuf[0], 8'hFF); expect_eq("03 ff", rbuf[1], 8'hFF);
    for (int i = 0; i < 8; i++) expect_eq("03 data", rbuf[2 + i], 8'h11 * (i + 1));
    expect_eq("03 ff", rbuf[10], 8'hFF);
    // switch to 8D-8D-8D: WREN, then 72h with address 00000000h and data 02h
    wren1s(); txn_begin(); send1s(8'h72); addr1s(32'h0, 4); send1s(8'h02); txn_end();
    // 8D: Read SFDP (5Ah, extension = inverse, 4 address bytes, 8 cycles)
    txn_begin(); cmd8(8'h5A); addr8(32'h0); dummy8(8); read8(16); txn_end();
    expect_eq("8D sfdp S", rbuf[0], "S"); expect_eq("8D sfdp F", rbuf[1], "F"); expect_eq("8D sfdp D", rbuf[2], "D"); expect_eq("8D sfdp P", rbuf[3], "P");
    // 8D: program 4 bytes at 0x100 (erased), read fast back (configured latency 16)
    wren8(); txn_begin(); cmd8(8'h02); addr8(32'h100); cyc8(8'hA5, 8'h5A, 1'b1); cyc8(8'h3C, 8'hC3, 1'b1); txn_end(); poll8();
    txn_begin(); cmd8(8'hEE); addr8(32'h100); dummy8(16); read8(8); txn_end();
    expect_eq("8D rd0", rbuf[0], 8'hA5); expect_eq("8D rd1", rbuf[1], 8'h5A); expect_eq("8D rd2", rbuf[2], 8'h3C); expect_eq("8D rd3", rbuf[3], 8'hC3);
    expect_eq("8D rd4", rbuf[4], 8'hFF); expect_eq("8D rd5", rbuf[5], 8'hFF);
    // 8D: erase the sector, read back erased
    wren8(); txn_begin(); cmd8(8'h20); addr8(32'h100); txn_end(); poll8();
    txn_begin(); cmd8(8'hEE); addr8(32'h100); dummy8(16); read8(4); txn_end();
    expect_eq("8D erased0", rbuf[0], 8'hFF); expect_eq("8D erased1", rbuf[1], 8'hFF);
    // Enter default protocol mode (FFh, 8D) returns to 1S: the ID reads in 1S again
    txn_begin(); cmd8(8'hFF); txn_end();
    txn_begin(); send1s(8'h9F); read1s(3); txn_end();
    expect_eq("1S id after FFh", rbuf[0], 8'hEF);
    #(10000);
    if (errors == 0) $display("XSPI CTRL_REF PASS");
    else begin $display("XSPI CTRL_REF FAIL: %0d mismatches", errors); fail = 1'b1; end
    done = 1'b1;
  end
endmodule
