// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Reference DP++ dual-mode personality (DisplayPort Interoperability Guideline 1.1, README section 37): a dual-mode SOURCE (role 0) or SINK (role 1).
// The analogue quantities cross the pins as integers (mV, pF); CA_DET is an input in mV, the DDC lines are open-drain (scl_lo / sda_lo pull low, scl_i / sda_i the resolved level).
// Source: samples CA_DET (below 800 mV an adaptor is plugged, DPIG 5.4.1), enables DDC or the AUX CH, reads the 16 byte ID at 80h / 81h (5.4.2) and the EDID through the
//   adaptor (E-DDC, offset write + repeated start read at A0h / A1h), and decides DisplayPort / DVI / HDMI mode.
// Sink: discovers the cable adaptor from CA_DET, then asserts HPD (5.4.3), reports the DMSINK_TERM level and DDC capacitance, and decides the DP_PWR output of a tethered
//   cable from the pin 13 / pin 14 levels (Table 5-2).
// fault (source): 1 both DDC and AUX CH enabled; 2 HDMI output without reading the ID; 3 DP_PWR 3.7 V; 4 lane to channel map wrong; 5 DDC pull-up 2.5 V.
// role 2: the CONNECTED_OFF entry request of a sink (DP-W6, README section 35): the sink sets CONNECTED_OFF_ENTRY_REQUESTED (DPCD 02005h bit 4) in an AUX responder (dp_auxs, below), pulses IRQ_HPD
//   and waits 1 s for the upstream device to write 1 to the bit over the AUX_CH. Faults: 10 (HPD falls although the request was cleared in time), 11 (HPD stays asserted after the 1 s), 12 (the clear
//   is acknowledged but the bit stays set), 13 (HPD de-asserted after 0.5 s, before the upstream device's 1 s ended), 14 (the AUX replies have 20 preamble zeros).
// The clock is 0.5 us (CPU = 2 clocks per us): one Manchester half bit of the AUX_CH per clock.
// DVI / HDMI mode (README section 37): after the ID and the EDID the source reads the adaptor type (register 10h) and, from a type 2 adaptor, the maximum TMDS clock (1Dh, units of 2.5 MHz; an LSPCON, A8h, also), compares
//   TMDS_KHZ with the limit (type 1, and any ID but A0h / A8h: 165 MHz; type 2: the register times 2.5 MHz, 00h / FFh: 165 MHz, at most 340 MHz), enables the adaptor's TMDS outputs (register 20h bit 0 = 0, type 2 only) and starts the TMDS output, or keeps it off.
//   fault 15: the source ignores the limit; 16: the TMDS outputs are never enabled (20h not written); 17: 20h is written with 1 (disabled). Register map: Linux drm_dp_dual_mode_helper (defined here: DP++ standard not in hand).
// fault (sink):   6 HPD before the discovery; 7 DMSINK_TERM 3.0 V in DVI / HDMI mode; 8 DDC capacitance 35 pF; 9 DP_PWR output decision inverted.
`timescale 1ps/1ps

module dp_dm #(
  parameter integer Q    = 8,         // clocks per quarter of an I2C bit cel (clk 0.5 us: 62.5 kHz)
  parameter integer CPU  = 2,         // clocks per microsecond
  parameter integer TMDS_KHZ = 25200  // the TMDS clock the source wants to drive in DVI / HDMI mode (kHz)
) (
  input  wire        clk,
  input  wire [1:0]  role,              // 0: dual-mode source, 1: dual-mode sink, 2: CONNECTED_OFF entry request of a sink
  input  wire [7:0]  fault,
  input  wire [15:0] ca_det_mv,
  input  wire        scl_i,
  input  wire        sda_i,
  input  wire        pin13,
  input  wire        pin14,
  input  wire        aux_i,           // the AUX_CH line as the sink sees it (the upstream device's drive), role 2
  input  wire        aux_ie,
  output reg         scl_lo,
  output reg         sda_lo,
  output reg         ddc_en,
  output reg         aux_en,
  output reg  [1:0]  mode,
  output reg         mode_v,
  output reg  [15:0] pwr_mv,
  output reg  [15:0] pull_mv,
  output reg  [15:0] term_mv,
  output reg  [7:0]  cap_pf,
  output reg  [7:0]  lane_map,
  output reg  [3:0]  aux_map,
  output reg         hpd,
  output reg         pwr_en,
  output reg         pwr_v,
  output wire        auxs_o,          // the sink's drive of the AUX_CH
  output wire        auxs_oe,
  output reg         tmds_en,         // role 0: the source starts its TMDS output (DVI / HDMI mode)
  output reg         tmds_ref,        // role 0: the source does not start it: the adaptor cannot pass the clock
  output reg         done
);
  localparam [127:0] ID = 128'h44502d48444d492041444150544f5204;   // "DP-HDMI ADAPTOR" 04h, byte 0 first

  // ---- top-level sequence -------------------------------------------------------------------------------------------------
  localparam integer S1 = 1000000 * CPU;   // 1 s in clocks
  localparam [3:0] T_WAIT = 4'd0, T_DISC = 4'd1, T_ID = 4'd2, T_IDW = 4'd3, T_EDID = 4'd4, T_EDW = 4'd5, T_MODE = 4'd6, T_END = 4'd7, T_PWR = 4'd8, T_CO = 4'd9, T_TYPE = 4'd10, T_TYPEW = 4'd11, T_MAXC = 4'd12, T_MAXW = 4'd13, T_LIM = 4'd14, T_LIMW = 4'd15;
  reg [31:0] tc;          // CONNECTED_OFF: clocks since the start of the state
  reg [31:0] tq;          // clocks since the start of the IRQ_HPD pulse
  reg        co_irq;      // the IRQ_HPD pulse started
  reg        co_in;       // the request was cleared in time
  wire       esi4, clr_ev;
  reg        esi_set, esi_clr;
  dp_auxs #(.DLY(100 * CPU)) auxs (.clk(clk), .aux_i(aux_i), .aux_ie(aux_ie), .aux_o(auxs_o), .aux_oe(auxs_oe), .esi_set(esi_set), .esi_clr(esi_clr), .noclr(fault == 8'd12), .shortpre(fault == 8'd14), .esi4(esi4), .clr_ev(clr_ev));
  reg [3:0]  top;
  reg [15:0] cnt;
  reg        plugged;
  reg        hdmi_id;

  // ---- I2C master engine ---------------------------------------------------------------------------------------------------
  localparam [2:0] O_START = 3'd0, O_RSTART = 3'd1, O_WRB = 3'd2, O_RDB = 3'd3, O_STOP = 3'd4, O_END = 3'd5;
  reg        run;          // sequence running
  reg [1:0]  seq;          // 0: ID read, 1: EDID read, 2: register read (offset ro, 1 byte into rdv), 3: register write (offset ro, data wd)
  reg [7:0]  ro, wd, rdv, maxreg;
  reg        type2;
  reg [5:0]  pc;           // index in the sequence
  reg [3:0]  cel;         // 0..7 data bit, 8 acknowledge cel (data ops); 0 for START / RSTART / STOP
  reg [1:0]  qn;
  reg [3:0]  qc;
  reg [7:0]  sh;
  reg        nack;         // the address byte was not acknowledged
  reg [127:0] idbuf;       // the ID read: byte 0 in bits 127:120
  reg [4:0]  nrd;

  reg [2:0]  op;
  reg [7:0]  val;
  reg        lastb;
  always @* begin
    op = O_END; val = 8'h00; lastb = 1'b0;
    case (seq)
      2'd0: begin
        if (pc == 0) op = O_START;
        else if (pc == 1) begin op = O_WRB; val = 8'h81; end
        else if (pc <= 17) begin op = O_RDB; lastb = (pc == 17); end
        else if (pc == 18) op = O_STOP;
      end
      2'd1: begin
        if (pc == 0) op = O_START;
        else if (pc == 1) begin op = O_WRB; val = 8'ha0; end
        else if (pc == 2) begin op = O_WRB; val = 8'h08; end
        else if (pc == 3) op = O_RSTART;
        else if (pc == 4) begin op = O_WRB; val = 8'ha1; end
        else if (pc <= 8) begin op = O_RDB; lastb = (pc == 8); end
        else if (pc == 9) op = O_STOP;
      end
      2'd2: begin
        if (pc == 0) op = O_START;
        else if (pc == 1) begin op = O_WRB; val = 8'h80; end
        else if (pc == 2) begin op = O_WRB; val = ro; end
        else if (pc == 3) op = O_RSTART;
        else if (pc == 4) begin op = O_WRB; val = 8'h81; end
        else if (pc == 5) begin op = O_RDB; lastb = 1'b1; end
        else if (pc == 6) op = O_STOP;
      end
      default: begin
        if (pc == 0) op = O_START;
        else if (pc == 1) begin op = O_WRB; val = 8'h80; end
        else if (pc == 2) begin op = O_WRB; val = ro; end
        else if (pc == 3) begin op = O_WRB; val = wd; end
        else if (pc == 4) op = O_STOP;
      end
    endcase
  end

  // bus levels (1 = released) for the current op / cel / quarter
  reg scl_n, sda_n;
  wire dataop = (op == O_WRB) || (op == O_RDB);
  wire sclq = (qn == 2'd1) || (qn == 2'd2);
  always @* begin
    scl_n = 1'b1; sda_n = 1'b1;
    case (op)
      O_START:  case (qn) 2'd0: begin scl_n = 1; sda_n = 1; end 2'd1: begin scl_n = 1; sda_n = 0; end default: begin scl_n = 0; sda_n = 0; end endcase
      O_RSTART: case (qn) 2'd0: begin scl_n = 0; sda_n = 1; end 2'd1: begin scl_n = 1; sda_n = 1; end 2'd2: begin scl_n = 1; sda_n = 0; end default: begin scl_n = 0; sda_n = 0; end endcase
      O_STOP:   case (qn) 2'd0: begin scl_n = 0; sda_n = 0; end 2'd1: begin scl_n = 1; sda_n = 0; end default: begin scl_n = 1; sda_n = 1; end endcase
      O_WRB: begin scl_n = sclq; sda_n = (cel < 4'd8) ? val[3'd7 - cel[2:0]] : 1'b1; end
      O_RDB: begin scl_n = sclq; sda_n = (cel < 4'd8) ? 1'b1 : lastb; end
      default: begin scl_n = 1; sda_n = 1; end
    endcase
  end

  wire qend = (qc == Q - 1);
  wire cel_end = qend && (qn == 2'd3);
  wire [3:0] cels_in_op = dataop ? 4'd9 : 4'd1;
  wire op_end = cel_end && (cel == cels_in_op - 4'd1);

  reg done_seq;            // the sequence ended (STOP sent or aborted)

  // the TMDS clock limit of the adaptor behind the source (kHz): a DVI cable adaptor and a type 1 adaptor 165 MHz, a type 2 adaptor or an LSPCON the register times 2.5 MHz (00h or FFh: 165 MHz), at most 340 MHz
  wire [19:0] reg_khz = {12'd0, maxreg} * 20'd2500;
  wire [19:0] lim_khz = (type2 && maxreg != 8'd0 && maxreg != 8'hff) ? ((reg_khz > 20'd340000) ? 20'd340000 : reg_khz) : 20'd165000;

  // ---- sequencer ----------------------------------------------------------------------------------------------------------
  initial begin
    scl_lo = 0; sda_lo = 0; ddc_en = 0; aux_en = 0; mode = 0; mode_v = 0; pwr_mv = 16'd3300; pull_mv = 16'd3300; term_mv = 16'd0; cap_pf = 8'd0;
    lane_map = 8'h00; aux_map = 4'h0; hpd = 0; pwr_en = 0; pwr_v = 0; done = 0; tmds_en = 0; tmds_ref = 0; ro = 0; wd = 0; rdv = 0; maxreg = 0; type2 = 0; tc = 0; tq = 0; co_irq = 0; co_in = 0; esi_set = 0; esi_clr = 0;
    top = T_WAIT; cnt = 0; plugged = 0; hdmi_id = 0; run = 0; seq = 0; pc = 0; cel = 0; qn = 0; qc = 0; sh = 0; nack = 0; idbuf = 0; nrd = 0; done_seq = 0;
  end

  always @(posedge clk) begin
    mode_v <= 1'b0;
    pwr_v  <= 1'b0;
    esi_set <= 1'b0;
    esi_clr <= 1'b0;
    scl_lo <= run ? ~scl_n : 1'b0;
    sda_lo <= run ? ~sda_n : 1'b0;
    cnt <= cnt + 16'd1;
    if (run) begin
      // sampling inside the cel: end of the third quarter
      if (qend && qn == 2'd2) begin
        if (op == O_WRB && cel == 4'd8) begin
          if (pc == 1 && sda_i) nack <= 1'b1;
        end
        if (op == O_RDB && cel < 4'd8) begin
          sh <= {sh[6:0], sda_i};
        end
      end
      if (qend) begin
        if (qn == 2'd3) qn <= 2'd0; else qn <= qn + 2'd1;
        qc <= 4'd0;
      end else qc <= qc + 4'd1;
      if (cel_end) begin
        // end of a cel
        if (op == O_RDB && cel == 4'd7) begin
          if (seq == 2'd0) idbuf <= {idbuf[119:0], sh};
          if (seq == 2'd2) rdv <= sh;
          nrd <= nrd + 5'd1;
        end
        if (!op_end) cel <= cel + 4'd1;
      end
      if (op_end) begin
        cel <= 4'd0;
        if (op == O_STOP) begin
          run <= 1'b0; done_seq <= 1'b1; pc <= 6'd0;
        end else if (op == O_WRB && cel == 4'd8 && nack) begin
          // the address was not acknowledged: jump to the STOP of the sequence
          pc <= (seq == 2'd0) ? 6'd18 : (seq == 2'd1) ? 6'd9 : (seq == 2'd2) ? 6'd6 : 6'd4;
        end else pc <= pc + 6'd1;
      end
    end
    case (top)
      T_WAIT: if (cnt == 16'd20) begin top <= T_DISC; end
      T_DISC: if (role == 2) begin
        // CONNECTED_OFF (DP2 5.2.5.1.2): HPD asserted (the sink is on, AUX_CH enabled), 5 ms later the entry is requested: bit 4 of 02005h set and an IRQ_HPD pulse of 750 us;
        // the upstream device has 1 s after the IRQ_HPD to clear the bit over the AUX_CH
        hpd <= 1'b1; aux_en <= 1'b1; tc <= 32'd0; tq <= 32'd0; co_irq <= 1'b0; co_in <= 1'b0; top <= T_CO;
      end else begin
        if (role == 0) begin
          if (ca_det_mv < 16'd800) begin
            plugged <= 1'b1;
            ddc_en <= 1'b1;
            aux_en <= (fault == 8'd1);
            top <= (fault == 8'd2) ? T_MODE : T_ID;
            hdmi_id <= 1'b1;
          end else begin
            plugged <= 1'b0;
            aux_en <= 1'b1;
            ddc_en <= (fault == 8'd1);
            top <= T_MODE;
          end
        end else begin
          plugged <= (ca_det_mv < 16'd800);
          top <= T_MODE;
        end
        cnt <= 16'd0;
      end
      T_ID: begin seq <= 2'd0; pc <= 6'd0; cel <= 4'd0; qn <= 2'd0; qc <= 4'd0; nack <= 1'b0; nrd <= 5'd0; done_seq <= 1'b0; run <= 1'b1; top <= T_IDW; end
      T_IDW: if (done_seq) begin
        hdmi_id <= !nack && (idbuf == ID);
        done_seq <= 1'b0;
        top <= T_EDID;
      end
      T_EDID: begin seq <= 2'd1; pc <= 6'd0; cel <= 4'd0; qn <= 2'd0; qc <= 4'd0; nack <= 1'b0; nrd <= 5'd0; done_seq <= 1'b0; run <= 1'b1; top <= T_EDW; end
      T_EDW: if (done_seq) begin done_seq <= 1'b0; top <= hdmi_id ? T_TYPE : T_MODE; cnt <= 16'd0; end
      // the adaptor type (register 10h), and of a type 2 adaptor the maximum TMDS clock (register 1Dh)
      T_TYPE: begin seq <= 2'd2; ro <= 8'h10; pc <= 6'd0; cel <= 4'd0; qn <= 2'd0; qc <= 4'd0; nack <= 1'b0; nrd <= 5'd0; done_seq <= 1'b0; run <= 1'b1; top <= T_TYPEW; end
      T_TYPEW: if (done_seq) begin
        done_seq <= 1'b0;
        type2 <= (rdv == 8'ha0) || (rdv == 8'ha8);
        top <= (rdv == 8'ha0 || rdv == 8'ha8) ? T_MAXC : T_MODE;
      end
      T_MAXC: begin seq <= 2'd2; ro <= 8'h1d; pc <= 6'd0; cel <= 4'd0; qn <= 2'd0; qc <= 4'd0; nack <= 1'b0; nrd <= 5'd0; done_seq <= 1'b0; run <= 1'b1; top <= T_MAXW; end
      T_MAXW: if (done_seq) begin done_seq <= 1'b0; maxreg <= rdv; top <= T_MODE; end
      T_MODE: begin
        if (role == 0) begin
          mode <= !plugged ? 2'd1 : (hdmi_id ? 2'd3 : 2'd2);
          lane_map <= (fault == 8'd4) ? 8'b11_00_10_01 : 8'b11_00_01_10;
          aux_map  <= 4'b0100;
          pwr_mv   <= (fault == 8'd3) ? 16'd3700 : 16'd3300;
          pull_mv  <= (fault == 8'd5) ? 16'd2500 : 16'd3300;
        end else begin
          mode <= plugged ? 2'd2 : 2'd1;
          term_mv <= !plugged ? 16'd1800 : ((fault == 8'd7) ? 16'd3000 : 16'd3300);
          cap_pf <= (fault == 8'd8) ? 8'd35 : 8'd25;
        end
        mode_v <= 1'b1;
        top <= (role == 0) ? ((plugged && TMDS_KHZ != 0) ? T_LIM : T_END) : T_PWR;
        cnt <= 16'd0;
      end
      // DVI / HDMI mode: the TMDS clock against the limit of the adaptor; the TMDS outputs of an HDMI adaptor are enabled (register 20h = 0) before the stream starts
      T_LIM: begin
        if ((TMDS_KHZ <= lim_khz) || fault == 8'd15) begin
          // TMDS_OEN (20h) bit 0 = TMDS_DISABLE: 0 enables the outputs. A type 1 adaptor has no such register (nothing is written); fault 16: the enable is never written, fault 17: the
          // wrong polarity is written (1 = disabled)
          if (hdmi_id && type2 && fault != 8'd16) begin seq <= 2'd3; ro <= 8'h20; wd <= (fault == 8'd17) ? 8'h01 : 8'h00; pc <= 6'd0; cel <= 4'd0; qn <= 2'd0; qc <= 4'd0; nack <= 1'b0; nrd <= 5'd0; done_seq <= 1'b0; run <= 1'b1; top <= T_LIMW; end
          else begin tmds_en <= 1'b1; top <= T_END; end
        end else begin tmds_ref <= 1'b1; top <= T_END; end
        cnt <= 16'd0;
      end
      T_LIMW: if (done_seq) begin done_seq <= 1'b0; tmds_en <= 1'b1; top <= T_END; cnt <= 16'd0; end
      T_CO: begin
        tc <= tc + 32'd1;
        if (!co_irq && tc == 5000 * CPU) begin
          esi_set <= 1'b1; hpd <= 1'b0; co_irq <= 1'b1; tq <= 32'd0;
        end
        if (co_irq) tq <= tq + 32'd1;
        if (co_irq && tq == 750 * CPU) hpd <= 1'b1;
        if (co_irq && clr_ev && tq < S1) co_in <= 1'b1;
        // cleared in time: CONNECTED_OFF keeps HPD asserted (fault 10 drops it); not cleared: the sink clears the bit and de-asserts HPD after the 1 s (fault 11 keeps it asserted)
        if (co_irq && co_in && fault == 8'd10 && tq == S1 + 100 * CPU) hpd <= 1'b0;
        if (co_irq && !co_in && fault != 8'd11 && tq == S1 + 3) begin esi_clr <= 1'b1; hpd <= 1'b0; end
        if (co_irq && !co_in && fault == 8'd13 && tq == S1 / 2) hpd <= 1'b0;
        if (co_irq && tq == S1 + 20000 * CPU) done <= 1'b1;
      end
      T_PWR: if (cnt == 16'd10) begin
        hpd <= 1'b1;
        // a tethered cable: the DP_PWR output is enabled for a DP_PWR user only (pin 13 L and pin 14 L)
        pwr_en <= (fault == 8'd9) ? (pin13 | pin14) : ~(pin13 | pin14);
        pwr_v <= 1'b1;
        top <= T_END; cnt <= 16'd0;
      end
      T_END: if (cnt == 16'd30) done <= 1'b1;
      default: ;
    endcase
    // fault 6: the sink asserts HPD at once, before it discovered the adaptor
    if (role == 1 && fault == 8'd6 && cnt == 16'd2 && top == T_WAIT) hpd <= 1'b1;
  end
endmodule

// The AUX_CH responder of a sink (DP2 3.4, 2.11) with one live DPCD register: LINK_SERVICE_IRQ_VECTOR_ESI0 (02005h), bit 4 CONNECTED_OFF_ENTRY_REQUESTED (Table 2-192: cleared when 1 is written by an
// AUX_CH write). Every other native address reads as zero and ignores writes. The line is sampled once per clock (one Manchester half bit of 0.5 us per clock): preamble zeros, the sync end, the body
// bits, the STOP; the reply follows DLY clocks (100 us) after the request, with 28 preamble zeros.
module dp_auxs #(
  parameter integer DLY = 200
) (
  input  wire clk,
  input  wire aux_i,
  input  wire aux_ie,
  output reg  aux_o,
  output reg  aux_oe,
  input  wire esi_set,      // the sink sets the request bit
  input  wire esi_clr,      // the sink clears the request bit (the 1 s timeout)
  input  wire noclr,        // fault: a write of 1 to the bit is acknowledged but does not clear it
  input  wire shortpre,     // fault: the reply has 20 preamble zeros instead of 28 (DP2 3.4.1: 26 .. 32)
  output reg  esi4,
  output reg  clr_ev        // pulse: the upstream device cleared the bit
);
  localparam [1:0] A_IDLE = 2'd0, A_RX = 2'd1, A_DLY = 2'd2, A_TX = 2'd3;
  reg [1:0]   ax;
  reg [1023:0] rh;
  integer     rn, p, nb, i, j, h, nh, nbody, dc, zr;
  reg [7:0]   rb [0:20];
  reg [7:0]   tb [0:16];
  reg [19:0]  addr;
  reg [3:0]   cmd;
  reg [4:0]   cnt;
  initial begin ax = A_IDLE; aux_o = 0; aux_oe = 0; esi4 = 0; clr_ev = 0; rn = 0; h = 0; nh = 0; nbody = 0; dc = 0; end

  always @(posedge clk) begin
    clr_ev <= 1'b0;
    if (esi_set) esi4 <= 1'b1;
    if (esi_clr) esi4 <= 1'b0;
    case (ax)
      A_IDLE: begin
        aux_oe <= 1'b0;
        if (aux_ie) begin rh[0] = aux_i; rn = 1; ax <= A_RX; end
      end
      A_RX: begin
        if (aux_ie) begin
          if (rn < 1000) rh[rn] = aux_i;
          rn = rn + 1;
        end else begin
          // decode: the preamble zeros (low, high), the sync end (four high, four low), the Manchester pairs of the body
          p = 0;
          while (p + 1 < rn && !rh[p] && rh[p + 1]) p = p + 2;
          p = p + 8;
          nb = 0;
          for (i = 0; i < 21; i = i + 1) rb[i] = 8'd0;
          while (p + 1 < rn && rh[p] != rh[p + 1] && nb < 168) begin
            rb[nb / 8] = {rb[nb / 8][6:0], rh[p]};
            nb = nb + 1;
            p = p + 2;
          end
          cmd = rb[0][7:4];
          addr = {rb[0][3:0], rb[1], rb[2]};
          cnt = rb[3][4:0] + 5'd1;                   // LEN + 1 bytes
          for (i = 0; i < 17; i = i + 1) tb[i] = 8'd0;
          if (nb >= 32 && cmd == 4'b1000) begin
            // native write: ACK (reply byte 0 = 00h); a write of 1 to bit 4 of 02005h clears the request
            nbody = 1;
            if (addr == 20'h02005 && rb[4][4] && esi4 && !noclr) begin esi4 <= 1'b0; clr_ev <= 1'b1; end
          end else if (nb >= 32 && cmd == 4'b1001) begin
            // native read: ACK and the data (zero except the request bit of 02005h)
            nbody = 1 + cnt;
            if (addr <= 20'h02005 && addr + cnt > 20'h02005) tb[1 + (20'h02005 - addr)][4] = esi4;
          end else nbody = 0;
          dc = 0;
          ax <= (nbody == 0) ? A_IDLE : A_DLY;
        end
      end
      A_DLY: begin
        dc = dc + 1;
        if (dc >= DLY) begin
          h = 0;
          zr = shortpre ? 20 : 28;
          nh = 2 * zr + 8 + 16 * nbody + 8;
          ax <= A_TX;
        end
      end
      A_TX: begin
        aux_oe <= 1'b1;
        if (h < nh) begin
          if (h < 2 * zr)                           aux_o <= h[0];
          else if (h < 2 * zr + 4)                  aux_o <= 1'b1;
          else if (h < 2 * zr + 8)                  aux_o <= 1'b0;
          else if (h < 2 * zr + 8 + 16 * nbody)     aux_o <= (((h - 2 * zr - 8) % 2) == 0) ? tb[(h - 2 * zr - 8) / 16][7 - (((h - 2 * zr - 8) / 2) % 8)] : ~tb[(h - 2 * zr - 8) / 16][7 - (((h - 2 * zr - 8) / 2) % 8)];
          else                                      aux_o <= ((h - (2 * zr + 8 + 16 * nbody)) < 4);
          h = h + 1;
        end else begin
          aux_oe <= 1'b0;
          ax <= A_IDLE;
        end
      end
      default: ax <= A_IDLE;
    endcase
  end
endmodule
