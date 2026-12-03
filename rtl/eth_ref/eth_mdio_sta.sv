// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference station management entity (STA) of the MDIO interface: Clause 22 management frames (22.2.4.5: PRE 32 ones, ST 01, OP, PHYAD, REGAD, TA, DATA) and
// the Clause 45 frames (45.3: ST 00, address / write / read / post-read-increment-address). It plays the transactions of tools/eth/mdio_script.txt (eth_mdio_script.svh) against
// the PHY of the testbench, launching each MDIO bit `sta_d` ps after the rising edge of MDC (plusarg +STA_D_PS, default 100000 ps) and sampling the PHY's answers at the rising
// edge; it compares every read with the scripted answer.
//
//   +FAULT=n (the rule it breaks): 1 ETH-D1 no preamble (frame 3: only the idle bit times of the bus)   2 ETH-D2 a Clause 22 frame with OP 00 (frame 3)   3 ETH-D3 turnaround 11 of a write (frame 3)
`timescale 1ps/1ps

module eth_mdio_sta (
  input  logic        mdc,
  input  logic        mdio_i,
  input  logic [7:0]  fault,
  output logic        sta_oe,
  output logic        sta_o,
  output logic        done,
  output logic [31:0] bad
);
  `include "eth_mdio_script.svh"

  integer sta_d, seed;
  integer i, k, pre;
  reg [15:0] rd;
  reg isread;
  reg [1:0] opx;
  reg c45x;

  task drive(input b);
    begin
      @(posedge mdc);
      #(sta_d);
      sta_oe = 1'b1;
      sta_o = b;
    end
  endtask

  task release_bus;
    begin
      @(posedge mdc);
      #(sta_d);
      sta_oe = 1'b0;
    end
  endtask

  task xfer(input c45, input [1:0] op, input [4:0] phy, input [4:0] reg_, input [15:0] data, input integer npre, input reg bad_ta);
    begin
      for (k = 0; k < npre; k = k + 1) drive(1'b1);
      drive(1'b0);
      drive(!c45);
      drive(op[1]);
      drive(op[0]);
      for (k = 4; k >= 0; k = k - 1) drive(phy[k]);
      for (k = 4; k >= 0; k = k - 1) drive(reg_[k]);
      isread = c45 ? (op == 2'd3 || op == 2'd2) : (op == 2'd2);
      if (isread) begin
        release_bus;
        @(posedge mdc);
        @(posedge mdc);
        for (k = 15; k >= 0; k = k - 1) begin
          @(posedge mdc);
          rd[k] = mdio_i;
        end
      end else begin
        drive(1'b1);
        drive(bad_ta);
        for (k = 15; k >= 0; k = k - 1) drive(data[k]);
        release_bus;
      end
    end
  endtask

  initial begin
    sta_oe = 1'b0; sta_o = 1'b1; done = 1'b0; bad = 0; rd = 16'h0000;
    if (!$value$plusargs("SEED=%d", seed)) seed = 0;
    sta_d = 100000;
    if (seed != 0) sta_d = 10000 + (seed * 40009) % 380001;   // a seed: a delay inside the legal 10 .. 390 ns
    if ($value$plusargs("STA_D_PS=%d", k)) sta_d = k;
    mdio_load();
    repeat (3) @(posedge mdc);
    for (i = 0; i < m_n; i = i + 1) begin
      pre = (fault == 8'd1 && i == 3) ? 0 : 32;
      opx = m_op[i];
      if (fault == 8'd2 && i == 3) opx = 2'b00;
      xfer(m_c45[i] != 0, opx, m_phy[i], m_reg[i], m_data[i], pre, (fault == 8'd3 && i == 3));
      if ((m_c45[i] != 0 ? (m_op[i] == 3 || m_op[i] == 2) : (m_op[i] == 2)) && rd !== m_data[i][15:0]) begin
        bad = bad + 1;
        $display("ETH TB: MDIO read %0d (C45=%0d PHY %0d REG %0d): got %h, expected %h", i, m_c45[i], m_phy[i], m_reg[i], rd, m_data[i][15:0]);
      end
      repeat (2) @(posedge mdc);
    end
    repeat (4) @(posedge mdc);
    $display("ETH TB: MDIO script transactions=%0d bad=%0d", m_n, bad);
    done = 1'b1;
  end
endmodule
