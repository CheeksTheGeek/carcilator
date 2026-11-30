// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// rv_dtm: the JTAG Debug Transport Module of RISC-V External Debug Support 0.13.2 (section 6.1): a TAP with a 5-bit instruction register,
// IDCODE (0x01, selected after reset), dtmcs (0x10), dmi (0x11) and BYPASS (0x1f; every other code selects BYPASS). The TAP state
// machine follows the TI primer SSYA002C Figure 3-3 like rtl/periph_ref/jtag_tap.sv (which has a fixed 4-bit IR and a different register
// set, so it cannot be reused). DMI requests cross from the TCK domain to the DM clock domain with a toggle handshake and two-flop
// synchronisers; the DTM answers busy (sticky op 3) when a request is still outstanding at Capture-DR.
//
// Registers capture on the rising TCK edge that leaves Capture-DR / Capture-IR, shift on every rising edge in a Shift state; the
// instruction register updates and TDO changes on the falling edge; the dmi / dtmcs update is done on the rising edge that leaves
// Update-DR (defined here). dtmcs.idle = IDLE, abits = ABITS, version = 1; dmi is ABITS + 34 bits.
//
// fault (simulation only, selected by the testbench with +DTM_FAULT=n):
//   1  no IDCODE register: the instruction register resets to BYPASS (checker RVD-D1)
//   2  IDCODE bit 0 reads 0 (RVD-D2)
//   3  dtmcs reserved bit 20 reads 1 (RVD-D3)
//   4  the data of a completed read is returned with bit 0 flipped (RVD-D13)
//   5  a DMI write is acknowledged but never reaches the Debug Module (RVD-D14)
//   6  dtmcs.abits reads 3 (RVD-D4)
//   7  a busy status is not sticky: the scan after the busy answer returns op 0 again (RVD-D5)
//   8  a nop scan after a nop scan answers busy (RVD-D6)
//   9  a completed read answers the reserved op value 1 (RVD-D7)
//   10 dtmcs.idle reads 0 although the DM needs time (RVD-D8; needs DMI_LAT > 0 to be busy at all)
//   11 dmireset / dmihardreset do not clear the sticky status (RVD-D9)
//   12 dtmcs.dmistat always reads 0 (RVD-D10)
//   13 instruction code 0x12 (reserved, must select BYPASS) selects a 5-bit register (RVD-D11)
// DMI_LAT (parameter): DM clocks the DTM waits between seeing a request and issuing it to the DM (0: none); with a latency of about
// one scan the next scan finds the operation outstanding and the DTM answers busy (op 3).

module rv_dtm #(
  parameter logic [31:0] IDCODE = 32'h15ee_d1ab,
  parameter int ABITS = 7,
  parameter int IDLE = 1,
  parameter int DMI_LAT = 0
) (
  input  logic        tck,
  input  logic        tms,
  input  logic        tdi,
  input  logic        trst_n,
  output logic        tdo,
  output logic        tdo_oe,
  // DMI master in the DM clock domain
  input  logic        clk,
  input  logic        rst_n,
  output logic        dmi_valid,
  output logic        dmi_write,
  output logic [ABITS-1:0] dmi_addr,
  output logic [31:0] dmi_wdata,
  input  logic [31:0] dmi_rdata,
  input  logic [3:0]  fault
);
  typedef enum logic [3:0] {
    TLR = 4'd0, RTI = 4'd1, SELDR = 4'd2, CAPDR = 4'd3, SHDR = 4'd4, EX1DR = 4'd5, PADR = 4'd6, EX2DR = 4'd7, UPDR = 4'd8,
    SELIR = 4'd9, CAPIR = 4'd10, SHIR = 4'd11, EX1IR = 4'd12, PAIR = 4'd13, EX2IR = 4'd14, UPIR = 4'd15
  } st_t;

  function automatic st_t nxt(input st_t s, input logic t);
    case (s)
      TLR:   nxt = t ? TLR : RTI;
      RTI:   nxt = t ? SELDR : RTI;
      SELDR: nxt = t ? SELIR : CAPDR;
      CAPDR: nxt = t ? EX1DR : SHDR;
      SHDR:  nxt = t ? EX1DR : SHDR;
      EX1DR: nxt = t ? UPDR : PADR;
      PADR:  nxt = t ? EX2DR : PADR;
      EX2DR: nxt = t ? UPDR : SHDR;
      UPDR:  nxt = t ? SELDR : RTI;
      SELIR: nxt = t ? TLR : CAPIR;
      CAPIR: nxt = t ? EX1IR : SHIR;
      SHIR:  nxt = t ? EX1IR : SHIR;
      EX1IR: nxt = t ? UPIR : PAIR;
      PAIR:  nxt = t ? EX2IR : PAIR;
      EX2IR: nxt = t ? UPIR : SHIR;
      default: nxt = t ? SELDR : RTI;
    endcase
  endfunction

  localparam int DRW = ABITS + 34;
  localparam logic [4:0] IR_IDCODE = 5'h01, IR_DTMCS = 5'h10, IR_DMI = 5'h11;

  st_t st;
  logic [4:0] ir_sh, ir;
  logic [DRW-1:0] dr_sh;
  logic [6:0] dr_len;               // length of the selected register - 1
  logic [1:0] sticky;
  logic req_tgl, ack_s1, ack_s2, rst_hard;
  logic [1:0] req_op;
  logic [ABITS-1:0] req_addr, last_addr;
  logic [31:0] req_data, rdata_q;
  logic ack_tgl, last_nop;
  wire [31:0] idc = (fault == 4'd2) ? (IDCODE & 32'hffff_fffe) : IDCODE;
  wire busy_now = (req_tgl != ack_s2);
  logic [31:0] dtmcs_v;
  always_comb begin
    dtmcs_v = 32'd0;
    dtmcs_v[20] = (fault == 4'd3);
    dtmcs_v[14:12] = (fault == 4'd10) ? 3'd0 : 3'(IDLE);
    dtmcs_v[11:10] = (fault == 4'd12) ? 2'd0 : sticky;
    dtmcs_v[9:4] = (fault == 4'd6) ? 6'd3 : 6'(ABITS);
    dtmcs_v[3:0] = 4'd1;
  end

  // rising edge: state, capture, shift, DMI update
  always_ff @(posedge tck or negedge trst_n) begin
    if (!trst_n) begin
      st <= TLR;
      dr_sh <= '0;
      ir_sh <= 5'd0;
      dr_len <= 7'd0;
      sticky <= 2'd0;
      req_tgl <= 1'b0;
      ack_s1 <= 1'b0;
      ack_s2 <= 1'b0;
      req_op <= 2'd0;
      req_addr <= '0;
      req_data <= 32'd0;
      last_addr <= '0;
      last_nop <= 1'b0;
    end else begin
      st <= nxt(st, tms);
      ack_s1 <= ack_tgl;
      ack_s2 <= ack_s1;
      case (st)
        CAPDR: begin
          if (ir == IR_IDCODE) begin
            dr_sh <= {{(DRW-32){1'b0}}, idc};
            dr_len <= 7'd31;
          end else if (ir == IR_DTMCS) begin
            dr_sh <= {{(DRW-32){1'b0}}, dtmcs_v};
            dr_len <= 7'd31;
          end else if (ir == IR_DMI) begin
            dr_len <= 7'(DRW - 1);
            if (sticky != 2'd0) begin
              dr_sh <= {last_addr, 32'd0, sticky};
              if (fault == 4'd7 && sticky == 2'd3) sticky <= 2'd0;
            end else if (busy_now) begin
              sticky <= 2'd3;
              dr_sh <= {last_addr, 32'd0, 2'd3};
            end else if (fault == 4'd8 && last_nop) begin
              sticky <= 2'd3;
              dr_sh <= {last_addr, 32'd0, 2'd3};
            end else if (fault == 4'd9) begin
              dr_sh <= {last_addr, 32'd0, 2'd1};
            end else begin
              dr_sh <= {last_addr, (fault == 4'd4) ? (rdata_q ^ 32'd1) : rdata_q, 2'd0};
            end
          end else if (fault == 4'd13 && ir == 5'h12) begin
            dr_sh <= {{(DRW-5){1'b0}}, 5'b00101};
            dr_len <= 7'd4;
          end else begin
            dr_sh <= '0;
            dr_len <= 7'd0;
          end
        end
        SHDR: dr_sh <= (dr_sh >> 1) | ({{(DRW-1){1'b0}}, tdi} << dr_len);
        UPDR: begin
          if (ir == IR_DTMCS) begin
            if ((dr_sh[16] || dr_sh[17]) && fault != 4'd11) sticky <= 2'd0;
          end else if (ir == IR_DMI) begin
            last_nop <= (dr_sh[1:0] == 2'd0);
            if (sticky == 2'd0 && !busy_now && (dr_sh[1:0] == 2'd1 || dr_sh[1:0] == 2'd2)) begin
              req_op <= dr_sh[1:0];
              req_addr <= dr_sh[ABITS+33:34];
              req_data <= dr_sh[33:2];
              last_addr <= dr_sh[ABITS+33:34];
              req_tgl <= ~req_tgl;
            end
          end
        end
        CAPIR: ir_sh <= 5'b00001;
        SHIR: ir_sh <= {tdi, ir_sh[4:1]};
        default: ;
      endcase
      if (nxt(st, tms) == TLR) st <= TLR;
    end
  end

  // falling edge: instruction register update, TDO
  always_ff @(negedge tck or negedge trst_n) begin
    if (!trst_n) begin
      ir <= (fault == 4'd1) ? 5'h1f : IR_IDCODE;
    end else begin
      if (st == UPIR) ir <= ir_sh;
      if (st == TLR) ir <= (fault == 4'd1) ? 5'h1f : IR_IDCODE;
    end
  end

  logic tdo_f, oe_f;
  wire shift_st = (st == SHDR) || (st == SHIR);
  always_ff @(negedge tck or negedge trst_n) begin
    if (!trst_n) begin
      tdo_f <= 1'b0;
      oe_f <= 1'b0;
    end else begin
      tdo_f <= (st == SHIR) ? ir_sh[0] : dr_sh[0];
      oe_f <= shift_st;
    end
  end
  assign tdo = tdo_f;
  assign tdo_oe = oe_f;

  // DM clock domain: a toggle of req_tgl is a request; answer with a toggle of ack_tgl after the access
  logic rq_s1, rq_s2, rq_seen, lat_run;
  int lat;
  assign dmi_write = (req_op == 2'd2);
  assign dmi_addr = req_addr;
  assign dmi_wdata = req_data;
  always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      rq_s1 <= 1'b0;
      rq_s2 <= 1'b0;
      rq_seen <= 1'b0;
      dmi_valid <= 1'b0;
      ack_tgl <= 1'b0;
      rdata_q <= 32'd0;
      lat_run <= 1'b0;
      lat <= 0;
    end else begin
      rq_s1 <= req_tgl;
      rq_s2 <= rq_s1;
      dmi_valid <= 1'b0;
      if (dmi_valid) begin
        // the access happens at this edge (rdata is combinational): capture the data and acknowledge
        if (!dmi_write) rdata_q <= dmi_rdata;
        ack_tgl <= ~ack_tgl;
      end else if (lat_run) begin
        // DMI_LAT clocks between the request and its issue to the DM
        if (lat <= 1) begin
          lat_run <= 1'b0;
          dmi_valid <= !(fault == 4'd5 && req_op == 2'd2);
          if (fault == 4'd5 && req_op == 2'd2) ack_tgl <= ~ack_tgl;
        end else lat <= lat - 1;
      end else if (rq_s2 != rq_seen) begin
        rq_seen <= rq_s2;
        if (DMI_LAT > 0) begin
          lat_run <= 1'b1;
          lat <= DMI_LAT;
        end else begin
          dmi_valid <= !(fault == 4'd5 && req_op == 2'd2);
          if (fault == 4'd5 && req_op == 2'd2) ack_tgl <= ~ack_tgl;
        end
      end
    end
  end
endmodule
