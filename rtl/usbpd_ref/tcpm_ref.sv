// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A Type-C Port Manager (TCPM) for the TCPCI E2E runs: an I2C controller (100 kHz, open drain: `*_lo` pulls the line low) that runs a Sink through the register interface of a
// USB Type-C Port Controller (USB Type-C Port Controller Interface R2 V1.3): ROLE_CONTROL (Rd), RECEIVE_DETECT, MESSAGE_HEADER_INFO, ALERT, the RECEIVE_BUFFER read, the
// TRANSMIT_BUFFER write and TRANSMIT of a Request for the vSafe5V PDO, COMMAND SinkVbus. The CC side, the BMC and the GoodCRC are the TCPC's. Each +fault is one misuse of the
// interface that exactly one rule of crates/usbpd reports:
//   100 a write to a register that is not in the register map (UPD-T1)   101 a write to the read-only CC_STATUS (UPD-T2)   102 COMMAND SourceVbusNondefaultVoltage without sourcing (UPD-T3)
//   103 a TRANSMIT_BUFFER write whose I2C_WRITE_BYTE_COUNT is not the number of bytes written (UPD-T4)   104 TRANSMIT with a reserved bit set (UPD-T5)
//   105 ROLE_CONTROL with DRP set and CC1 / CC2 both Open (UPD-T6)   106 a RECEIVE_BUFFER read of one byte more than READABLE_BYTE_COUNT (UPD-T7)
`timescale 1ps/1ps

module tcpm_ref (
  input  wire [7:0] fault,
  input  wire       scl,
  input  wire       sda,
  input  wire       alert_n,
  output reg        scl_lo,
  output reg        sda_lo,
  output reg        done
);
  localparam integer HALF = 5000000;     // 5 us: 100 kHz
  localparam integer Q = 1250000;
  localparam [6:0] ADDR = 7'h50;

  reg [7:0] rxb [0:63];
  reg [7:0] wb [0:63];
  reg [7:0] alo, ahi;
  reg       ack;
  integer   i, n, polls;
  reg       got;

  initial begin scl_lo = 0; sda_lo = 0; done = 0; end

  task i2c_start;
    begin
      scl_lo = 0; sda_lo = 0; #HALF;
      sda_lo = 1; #HALF;
      scl_lo = 1; #Q;
    end
  endtask

  task i2c_rstart;
    begin
      sda_lo = 0; #Q;
      scl_lo = 0; #HALF;
      sda_lo = 1; #HALF;
      scl_lo = 1; #Q;
    end
  endtask

  task i2c_stop;
    begin
      sda_lo = 1; #Q;
      scl_lo = 0; #HALF;
      sda_lo = 0; #HALF;
    end
  endtask

  task i2c_wbyte(input [7:0] b);
    integer k;
    begin
      for (k = 7; k >= 0; k = k - 1) begin
        sda_lo = ~b[k]; #Q;
        scl_lo = 0; #HALF;
        scl_lo = 1; #Q;
      end
      sda_lo = 0; #Q;
      scl_lo = 0; #(HALF / 2);
      ack = ~sda; #(HALF / 2);
      scl_lo = 1; #Q;
    end
  endtask

  task i2c_rbyte(output [7:0] b, input last);
    integer k;
    begin
      sda_lo = 0;
      for (k = 7; k >= 0; k = k - 1) begin
        #Q; scl_lo = 0; #(HALF / 2);
        b[k] = sda; #(HALF / 2);
        scl_lo = 1;
      end
      sda_lo = ~last; #Q;
      scl_lo = 0; #HALF;
      scl_lo = 1; #Q;
    end
  endtask

  // register write: the register address and `cnt` data bytes of wb[0 .. cnt-1]
  task wr_reg(input [7:0] r, input integer cnt);
    integer k;
    begin
      i2c_start; i2c_wbyte({ADDR, 1'b0}); i2c_wbyte(r);
      for (k = 0; k < cnt; k = k + 1) i2c_wbyte(wb[k]);
      i2c_stop; #(5 * HALF);
    end
  endtask

  // register read: `cnt` bytes from register r into rxb[0 ..]
  task rd_reg(input [7:0] r, input integer cnt);
    integer k;
    begin
      i2c_start; i2c_wbyte({ADDR, 1'b0}); i2c_wbyte(r);
      i2c_rstart; i2c_wbyte({ADDR, 1'b1});
      for (k = 0; k < cnt; k = k + 1) i2c_rbyte(rxb[k], k == cnt - 1);
      i2c_stop; #(5 * HALF);
    end
  endtask

  task wr1(input [7:0] r, input [7:0] v);
    begin wb[0] = v; wr_reg(r, 1); end
  endtask

  task clear_alert(input [7:0] lo, input [7:0] hi);
    begin wb[0] = lo; wb[1] = hi; wr_reg(8'h10, 2); end
  endtask

  // wait for an ALERT bit of the low byte (the other bits are cleared as they come), at most `ms` ms
  task wait_alert(input [7:0] mask, input integer ms);
    integer t0;
    begin
      got = 0; polls = 0;
      while (!got && polls < ms) begin
        rd_reg(8'h10, 2); alo = rxb[0]; ahi = rxb[1];
        if ((alo & mask) != 0) got = 1;
        else begin
          if (alo != 0 || ahi != 0) clear_alert(alo, ahi);
          #(1000000000); polls = polls + 1;
        end
      end
    end
  endtask

  initial begin
    #(2000000000);
    // the port: Rd on both CC pins, receive SOP and Hard Reset, the header info of a Sink / UFP
    wr1(8'h1A, 8'h0a);
    wr1(8'h2F, 8'h21);
    wr1(8'h2E, 8'h04);
    clear_alert(8'hff, 8'hff);
    if (fault == 8'd100) begin wb[0] = 8'd1; wr_reg(8'h40, 1); end
    if (fault == 8'd101) begin wb[0] = 8'd0; wr_reg(8'h1D, 1); end
    // Source_Capabilities
    wait_alert(8'h04, 3000);
    if (got) begin
      rd_reg(8'h30, 1); n = rxb[0];
      rd_reg(8'h30, n + 1 + ((fault == 8'd106) ? 1 : 0));
      clear_alert(8'h04, 8'h00);
      // the Request for the vSafe5V PDO: header 1082h (Request, one object, Revision 3.x), RDO position 1, 900 mA
      wb[0] = 8'd6;
      wb[1] = 8'h82; wb[2] = 8'h10; wb[3] = 8'h5A; wb[4] = 8'h68; wb[5] = 8'h01; wb[6] = 8'h10;
      wr_reg(8'h51, 7);
      wb[0] = (fault == 8'd104) ? 8'h28 : 8'h20;
      wr_reg(8'h50, 1);
      wait_alert(8'h40, 100);
      clear_alert(8'h40, 8'h00);
      // Accept, PS_RDY
      wait_alert(8'h04, 1000);
      rd_reg(8'h30, 1); n = rxb[0]; rd_reg(8'h30, n + 1); clear_alert(8'h04, 8'h00);
      wait_alert(8'h04, 1000);
      if (got) begin rd_reg(8'h30, 1); n = rxb[0]; rd_reg(8'h30, n + 1); clear_alert(8'h04, 8'h00); end
      wr1(8'h23, 8'h55);                                                 // COMMAND SinkVbus
      if (fault == 8'd102) wr1(8'h23, 8'h88);
      if (fault == 8'd103) begin
        wb[0] = 8'd9; wb[1] = 8'h82; wb[2] = 8'h10; wb[3] = 8'h5A; wb[4] = 8'h68; wb[5] = 8'h01; wb[6] = 8'h10;
        wr_reg(8'h51, 7);
      end
      if (fault == 8'd105) begin wr1(8'h1A, 8'h4F); wr1(8'h1A, 8'h0a); end
    end
    done = 1;
  end
endmodule
