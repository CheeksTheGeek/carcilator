// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Independent SystemVerilog xSPI NOR flash target reference (written from JESD251D, JESD251-1.01 and JESD216H, not from the Rust model).
// Commands: 1S-1S-1S 9Fh (JEDEC ID), 05h, 06h, 04h, 03h, 0Bh, 5Ah (Read SFDP, 3-byte address, 8 wait cycles), 02h, 20h, 72h (Write
// Configuration Register 2: address 00000000h data 02h selects 8D-8D-8D); 8D-8D-8D Profile 1.0 (command + inverted extension) 06h, 04h,
// 05h (4 address bytes, 8 cycles, status repeated in both bytes of the word), EEh (Read Fast, 4 address bytes, 16 cycles), 5Ah (4 address
// bytes, 8 cycles), 02h, 20h, FFh (Enter default protocol mode). The SFDP image is read from sfdp.hex (tools/xspi/gen_sfdp.py).
// Read data: D0 is driven at the Lth rising edge after the last modifier edge (L = wait cycles), then one byte per CK edge with DS following CK.
`timescale 1ps/1ps

module xspi_target_ref #(
  parameter int SIZE_LOG2 = 20,
  parameter string SFDP_HEX = "sfdp.hex"
) (
  input  logic       cs_n,
  input  logic       ck,
  input  logic [7:0] io_i,
  output logic [7:0] io_o,
  output logic [7:0] io_oe,
  output logic       ds_o,
  output logic       ds_oe
);
  localparam int SIZE = 1 << SIZE_LOG2;
  logic [7:0] mem [0:SIZE-1];
  logic [7:0] sfdp [0:255];
  initial begin
    for (int i = 0; i < SIZE; i++) mem[i] = 8'hFF;
    for (int i = 0; i < 256; i++) sfdp[i] = 8'hFF;
    $readmemh(SFDP_HEX, sfdp);
    io_o = 8'h00; io_oe = 8'h00; ds_o = 1'b0; ds_oe = 1'b0;
  end

  localparam int P_CMD = 0, P_EXT = 1, P_MOD = 2, P_LAT = 3, P_DIN = 4, P_DOUT = 5, P_END = 6, P_IGN = 7;
  localparam int O_NONE = 0, O_ID = 1, O_SR = 2, O_WREN = 3, O_WRDI = 4, O_READ = 5, O_SFDP = 6, O_PROG = 7, O_ERASE = 8, O_CFG2 = 9, O_FF = 10;

  // +FAULT=n: 1 read data bit flipped, 2 one wait cycle too few in 8D reads, 3 status register WIP bit never set
  integer fault;
  initial begin fault = 0; void'($value$plusargs("FAULT=%d", fault)); end

  logic       mode8;                 // 0: 1S-1S-1S, 1: 8D-8D-8D
  logic [7:0] sr;                    // bit 0 WIP, bit 1 WEL
  logic [7:0] dummy_cfg;
  initial begin mode8 = 1'b0; sr = 8'h00; dummy_cfg = 8'd16; end

  integer     phase, op, nmod, lat, nbit, nout, ndin;
  logic [7:0] cmd, acc;
  logic [31:0] addr;
  logic [7:0] dbuf [0:255];
  logic       busy_ev;
  logic [7:0] bv;
  logic [31:0] job_addr;
  integer     job_kind, job_n;
  logic [7:0] job_data [0:255];

  function automatic integer lookup(input logic m8, input logic [7:0] c);
    if (!m8) begin
      case (c)
        8'h9F: lookup = O_ID;   8'h05: lookup = O_SR;    8'h06: lookup = O_WREN; 8'h04: lookup = O_WRDI;
        8'h03: lookup = O_READ; 8'h0B: lookup = O_READ;  8'h5A: lookup = O_SFDP; 8'h02: lookup = O_PROG;
        8'h20: lookup = O_ERASE; 8'h72: lookup = O_CFG2; default: lookup = O_NONE;
      endcase
    end else begin
      case (c)
        8'h05: lookup = O_SR;   8'h06: lookup = O_WREN;  8'h04: lookup = O_WRDI; 8'hEE: lookup = O_READ;
        8'h5A: lookup = O_SFDP; 8'h02: lookup = O_PROG;  8'h20: lookup = O_ERASE; 8'hFF: lookup = O_FF;
        default: lookup = O_NONE;
      endcase
    end
  endfunction

  // modifier bytes and wait cycles of an operation in the current mode
  task automatic shape(input integer o, input logic m8);
    case (o)
      O_ID:    begin nmod = 0; lat = 0; end
      O_SR:    begin nmod = m8 ? 4 : 0; lat = m8 ? 8 : 0; end
      O_READ:  begin nmod = m8 ? 4 : 3; lat = m8 ? (fault == 2 ? dummy_cfg - 1 : dummy_cfg) : (cmd == 8'h0B ? 8 : 0); end
      O_SFDP:  begin nmod = m8 ? 4 : 3; lat = 8; end
      O_PROG:  begin nmod = m8 ? 4 : 3; lat = 0; end
      O_ERASE: begin nmod = m8 ? 4 : 3; lat = 0; end
      O_CFG2:  begin nmod = 4; lat = 0; end
      default: begin nmod = 0; lat = 0; end
    endcase
  endtask

  // after the command (and extension): what comes next
  task automatic after_cmd();
    shape(op, mode8);
    if (nmod > 0) phase = P_MOD;
    else after_mod();
  endtask

  task automatic after_mod();
    case (op)
      O_ID, O_SR, O_READ, O_SFDP: begin
        phase = (lat == 0 && !mode8) ? P_DOUT : P_LAT;
        nout = 0;
      end
      O_PROG, O_CFG2: begin phase = P_DIN; ndin = 0; end
      default: phase = P_END;
    endcase
  endtask

  function automatic logic [7:0] rdbyte(input integer o, input integer n);
    logic [31:0] a;
    case (o)
      O_ID: begin
        case (n % 3) 0: rdbyte = 8'hEF; 1: rdbyte = 8'h40; default: rdbyte = 8'h14; endcase
      end
      O_SR: rdbyte = sr;
      O_SFDP: begin a = (addr & 32'h00FFFFFF) + n; rdbyte = (a < 256) ? sfdp[a[7:0]] : 8'hFF; end
      default: begin a = addr + n; rdbyte = mem[a & (SIZE - 1)] ^ ((fault == 1 && n == 3) ? 8'h01 : 8'h00); end
    endcase
  endfunction

  // ---- transaction start / end
  always @(negedge cs_n) begin
    phase = P_CMD; nbit = 0; acc = 8'h00; addr = 32'h0; nmod = 0; lat = 0; ndin = 0; nout = 0; op = O_NONE;
    if (mode8) begin ds_oe = 1'b1; ds_o = 1'b0; end
  end

  always @(posedge cs_n) begin
    io_oe = 8'h00; ds_oe = 1'b0; ds_o = 1'b0;
    if (phase != P_IGN && phase != P_CMD && !(phase == P_EXT) && !(phase == P_MOD)) begin
      case (op)
        O_WREN: sr[1] = 1'b1;
        O_WRDI: sr[1] = 1'b0;
        O_FF:   mode8 = 1'b0;
        O_CFG2: if (sr[1] && ndin >= 1) begin
                  if (dbuf[0][3:0] == 4'd2) mode8 = 1'b1; else if (dbuf[0][3:0] == 4'd0) mode8 = 1'b0;
                  sr[1] = 1'b0;
                end
        O_PROG: if (sr[1] && !sr[0] && ndin >= 1) begin
                  job_kind = 1; job_addr = addr; job_n = mode8 ? (ndin & ~1) : ndin;
                  for (int i = 0; i < 256; i++) job_data[i] = dbuf[i];
                  sr[0] = (fault == 3) ? 1'b0 : 1'b1; busy_ev = ~busy_ev;
                end
        O_ERASE: if (sr[1] && !sr[0]) begin
                  job_kind = 2; job_addr = addr; sr[0] = 1'b1; busy_ev = ~busy_ev;
                end
        default: ;
      endcase
    end
  end
  initial busy_ev = 1'b0;

  // the busy time: page program 64 us, 4 KB erase 1 ms (JESD216H 6.4.13 / 6.4.14 values of the SFDP image)
  always @(busy_ev) begin
    integer k, n;
    logic [31:0] a, base;
    k = job_kind; a = job_addr; n = job_n;
    if (k == 1) begin
      #(64000000);
      base = a & ~32'hFF;
      for (int i = 0; i < n; i++) mem[(base + ((a - base + i) & 32'hFF)) & (SIZE - 1)] = mem[(base + ((a - base + i) & 32'hFF)) & (SIZE - 1)] & job_data[i];
    end else begin
      #(1000000000);
      base = a & ~32'hFFF;
      for (int i = 0; i < 4096; i++) mem[(base + i) & (SIZE - 1)] = 8'hFF;
    end
    sr[0] = 1'b0; sr[1] = 1'b0;
  end

  // ---- bus edges
  always @(posedge ck or negedge ck) begin
    if (!cs_n) begin
      if (!mode8) begin
        if (ck) begin
          // 1S: bits on the rising edge (IO0), wait cycles counted on rising edges
          case (phase)
            P_CMD: begin
              acc = {acc[6:0], io_i[0]}; nbit = nbit + 1;
              if (nbit == 8) begin
                cmd = acc; nbit = 0; acc = 8'h00; op = lookup(1'b0, cmd);
                if (op == O_NONE) phase = P_IGN; else after_cmd();
              end
            end
            P_MOD: begin
              acc = {acc[6:0], io_i[0]}; nbit = nbit + 1;
              if (nbit == 8) begin
                addr = {addr[23:0], acc}; nbit = 0; acc = 8'h00; nmod = nmod - 1;
                if (nmod == 0) after_mod();
              end
            end
            P_LAT: begin
              lat = lat - 1;
              if (lat <= 0) begin phase = P_DOUT; nout = 0; end
            end
            P_DIN: begin
              acc = {acc[6:0], io_i[0]}; nbit = nbit + 1;
              if (nbit == 8) begin
                if (ndin < 256) dbuf[ndin] = acc;
                ndin = ndin + 1; nbit = 0; acc = 8'h00;
              end
            end
            default: ;
          endcase
        end else begin
          // data bit n changes on the falling edge
          if (phase == P_DOUT) begin
            bv = rdbyte(op, nout / 8) >> (7 - (nout % 8));
            io_o = {6'b0, bv[0], 1'b0};
            io_oe = 8'h02;
            nout = nout + 1;
          end
        end
      end else begin
        // 8D: one byte per edge
        case (phase)
          P_CMD: begin
            cmd = io_i; op = lookup(1'b1, cmd);
            phase = (op == O_NONE) ? P_IGN : P_EXT;
          end
          P_EXT: begin
            if (io_i != ~cmd) phase = P_IGN; else after_cmd();
          end
          P_MOD: begin
            addr = {addr[23:0], io_i}; nmod = nmod - 1;
            if (nmod == 0) after_mod();
          end
          P_LAT: begin
            if (ck) begin
              if (lat == 0) begin
                phase = P_DOUT;
                io_o = rdbyte(op, nout); io_oe = 8'hFF; ds_o = 1'b1; nout = nout + 1;
              end else lat = lat - 1;
            end
          end
          P_DOUT: begin
            io_o = rdbyte(op, nout); io_oe = 8'hFF; ds_o = ck; nout = nout + 1;
          end
          P_DIN: begin
            if (ndin < 256) dbuf[ndin] = io_i;
            ndin = ndin + 1;
          end
          default: ;
        endcase
      end
    end
  end
endmodule
