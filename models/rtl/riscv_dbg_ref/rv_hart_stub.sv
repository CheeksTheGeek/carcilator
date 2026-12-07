// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// rv_hart_stub: a tiny hart for the RISC-V debug reference (rv_dm). It has no instruction set: while running, every clock "executes"
// one instruction (pc += 4, instret += 1). It implements the debug side of a hart (RISC-V External Debug Support 0.13.2):
//   * Debug Mode entry on a halt request (dcsr.cause 3), after a single step (cause 4), out of reset with halt-on-reset (cause 5)
//   * dpc = the address of the next instruction on entry (spec 4.8.2, Table 4.3); resume at dpc; dcsr.step single steps one instruction
//   * 32 GPRs (x0 reads 0) and the CSRs dcsr 0x7b0, dpc 0x7b1, mscratch 0x340, misa 0x301, mhartid 0xf14 for the abstract Access Register
//     command; every other register number does not exist (acc_ok = 0)
//   * hart reset (hart_reset held high): registers to reset values, the hart is "in reset"; a hart that was halted, has haltreq or has
//     resethaltreq set comes out of reset halted at the reset vector (spec 3.2, 4.5)
//
// reason (what the stub knows, exported for the checker's probe): 1 halt request, 2 ebreak (never here), 3 step, 4 halt out of reset
// fault_h (simulation only, selected by the testbench with +FAULT=n through rv_dm):
//   1  a halt request is ignored
//   2  dpc = pc + 4 on entry for a halt request
//   3  dcsr.cause = 2 (trigger) for a halt request
//   4  a single step executes two instructions
//   5  resuming leaves the pc at dpc + 4
//   6  dcsr.xdebugver reads 0 in Debug Mode
//   7  a hart leaving reset ignores resethaltreq

module rv_hart_stub #(
  parameter logic [31:0] HARTID = 32'd0,
  parameter logic [31:0] RESET_PC = 32'h8000_0000
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic        hart_reset,
  input  logic        haltreq,
  input  logic        resethaltreq,
  input  logic        resume_pulse,
  input  logic [3:0]  fault_h,
  // abstract register access (the DM only issues it to a halted hart)
  input  logic        acc_valid,
  input  logic        acc_write,
  input  logic [15:0] acc_regno,
  input  logic [31:0] acc_wdata,
  output logic [31:0] acc_rdata,
  output logic        acc_ok,
  // state
  output logic        halted,
  output logic        resumeack,
  output logic        in_reset,
  output logic [31:0] pc,
  output logic [31:0] dpc,
  output logic [31:0] dcsr,
  output logic [31:0] instret,
  output logic [2:0]  reason,
  output logic        ev_halt,
  output logic        ev_resume
);
  logic [31:0] x [0:31];
  logic [31:0] mscratch;
  logic halted_q, resume_q, stepping, was_halted;

  assign halted = halted_q && !in_reset;

  // abstract access: GPRs 0x1000-0x101f, CSRs
  always_comb begin
    acc_ok = 1'b1;
    acc_rdata = 32'd0;
    if (acc_regno >= 16'h1000 && acc_regno <= 16'h101f) begin
      acc_rdata = (acc_regno == 16'h1000) ? 32'd0 : x[acc_regno[4:0]];
    end else begin
      case (acc_regno)
        16'h7b0: acc_rdata = dcsr;
        16'h7b1: acc_rdata = dpc;
        16'h340: acc_rdata = mscratch;
        16'h301: acc_rdata = 32'h4000_0100;
        16'h0f14: acc_rdata = HARTID;
        default: acc_ok = 1'b0;
      endcase
    end
  end

  wire step_bit = dcsr[2];

  always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      halted_q <= 1'b0;
      resumeack <= 1'b0;
      in_reset <= 1'b0;
      pc <= RESET_PC;
      dpc <= 32'd0;
      dcsr <= {4'd4, 28'd3};
      instret <= 32'd0;
      reason <= 3'd0;
      ev_halt <= 1'b0;
      ev_resume <= 1'b0;
      mscratch <= 32'd0;
      resume_q <= 1'b0;
      stepping <= 1'b0;
      was_halted <= 1'b0;
      for (int i = 0; i < 32; i++) x[i] <= 32'd0;
    end else begin
      ev_halt <= 1'b0;
      ev_resume <= 1'b0;
      resume_q <= 1'b0;
      // abstract register writes (a command on a halted hart)
      if (acc_valid && acc_write && acc_ok) begin
        if (acc_regno >= 16'h1001 && acc_regno <= 16'h101f) x[acc_regno[4:0]] <= acc_wdata;
        else if (acc_regno == 16'h7b0) dcsr <= (dcsr & ~32'h0000_b004) | (acc_wdata & 32'h0000_b004);
        else if (acc_regno == 16'h7b1) dpc <= acc_wdata;
        else if (acc_regno == 16'h340) mscratch <= acc_wdata;
      end
      if (hart_reset) begin
        if (!in_reset) begin
          was_halted <= halted_q;
          in_reset <= 1'b1;
          resumeack <= 1'b0;
          stepping <= 1'b0;
        end
      end else if (in_reset) begin
        // leaving reset: architectural state to its reset values (dcsr keeps its cause when it was halted)
        in_reset <= 1'b0;
        pc <= RESET_PC;
        instret <= 32'd0;
        mscratch <= 32'd0;
        for (int i = 0; i < 32; i++) x[i] <= 32'd0;
        dcsr <= {4'd4, 22'd0, 6'd3};
        halted_q <= 1'b0;
        if (haltreq || (resethaltreq && fault_h != 4'd7) || was_halted) begin
          halted_q <= 1'b1;
          dpc <= RESET_PC;
          dcsr <= {4'd4, 19'd0, (resethaltreq && fault_h != 4'd7) ? 3'd5 : (was_halted ? dcsr[8:6] : 3'd3), 6'd3};
          reason <= (resethaltreq && fault_h != 4'd7) ? 3'd4 : 3'd1;
          ev_halt <= 1'b1;
        end
      end else if (halted_q) begin
        if (resume_pulse) begin
          resumeack <= 1'b0;
          resume_q <= 1'b1;
        end
        if (resume_q) begin
          halted_q <= 1'b0;
          pc <= (fault_h == 4'd5) ? dpc + 32'd4 : dpc;
          resumeack <= 1'b1;
          stepping <= step_bit;
          ev_resume <= 1'b1;
        end
      end else begin
        if (resume_pulse) resumeack <= 1'b0;
        if (haltreq && fault_h != 4'd1) begin
          halted_q <= 1'b1;
          dpc <= (fault_h == 4'd2) ? pc + 32'd4 : pc;
          dcsr <= {(fault_h == 4'd6) ? 4'd0 : 4'd4, dcsr[27:9], (fault_h == 4'd3) ? 3'd2 : 3'd3, dcsr[5:0]};
          reason <= 3'd1;
          stepping <= 1'b0;
          ev_halt <= 1'b1;
        end else begin
          pc <= pc + ((stepping && fault_h == 4'd4) ? 32'd8 : 32'd4);
          instret <= instret + ((stepping && fault_h == 4'd4) ? 32'd2 : 32'd1);
          if (stepping) begin
            halted_q <= 1'b1;
            dpc <= pc + ((fault_h == 4'd4) ? 32'd8 : 32'd4);
            dcsr <= {4'd4, dcsr[27:9], 3'd4, dcsr[5:0]};
            reason <= 3'd3;
            stepping <= 1'b0;
            ev_halt <= 1'b1;
          end
        end
      end
    end
  end
endmodule
