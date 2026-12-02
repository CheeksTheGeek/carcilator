// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Reference DP++ dual-mode personality (DisplayPort Interoperability Guideline 1.1, README section 37): a dual-mode SOURCE (role 0) or SINK (role 1).
// The analogue quantities cross the pins as integers (mV, pF); CA_DET is an input in mV, the DDC lines are open-drain (scl_lo / sda_lo pull low, scl_i / sda_i the resolved level).
// Source: samples CA_DET (below 800 mV an adaptor is plugged, DPIG 5.4.1), enables DDC or the AUX CH, reads the 16 byte ID at 80h / 81h (5.4.2) and the EDID through the
//   adaptor (E-DDC, offset write + repeated start read at A0h / A1h), and decides DisplayPort / DVI / HDMI mode.
// Sink: discovers the cable adaptor from CA_DET, then asserts HPD (5.4.3), reports the DMSINK_TERM level and DDC capacitance, and decides the DP_PWR output of a tethered
//   cable from the pin 13 / pin 14 levels (Table 5-2).
// fault (source): 1 both DDC and AUX CH enabled; 2 HDMI output without reading the ID; 3 DP_PWR 3.7 V; 4 lane to channel map wrong; 5 DDC pull-up 2.5 V.
// role 2: the CONNECTED_OFF entry request of a sink (DP-W6), faults 10 (HPD falls although the request was cleared in time) and 11 (HPD stays asserted after the 1 s).
// fault (sink):   6 HPD before the discovery; 7 DMSINK_TERM 3.0 V in DVI / HDMI mode; 8 DDC capacitance 35 pF; 9 DP_PWR output decision inverted.
`timescale 1ps/1ps

module dp_dm #(
  parameter integer Q    = 4          // clocks per quarter of an I2C bit cel (clk 1 us: 62.5 kHz)
) (
  input  wire        clk,
  input  wire [1:0]  role,              // 0: dual-mode source, 1: dual-mode sink, 2: CONNECTED_OFF entry request of a sink
  input  wire [7:0]  fault,
  input  wire [15:0] ca_det_mv,
  input  wire        scl_i,
  input  wire        sda_i,
  input  wire        pin13,
  input  wire        pin14,
  input  wire        co_clr,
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
  output reg         co_req,
  output reg         done
);
  localparam [127:0] ID = 128'h44502d48444d492041444150544f5204;   // "DP-HDMI ADAPTOR" 04h, byte 0 first

  // ---- top-level sequence -------------------------------------------------------------------------------------------------
  localparam [3:0] T_WAIT = 4'd0, T_DISC = 4'd1, T_ID = 4'd2, T_IDW = 4'd3, T_EDID = 4'd4, T_EDW = 4'd5, T_MODE = 4'd6, T_END = 4'd7, T_PWR = 4'd8, T_CO = 4'd9;
  reg [31:0] tc;          // CONNECTED_OFF: clocks since the request
  reg        co_in;       // the request was cleared in time
  reg [3:0]  top;
  reg [15:0] cnt;
  reg        plugged;
  reg        hdmi_id;

  // ---- I2C master engine ---------------------------------------------------------------------------------------------------
  localparam [2:0] O_START = 3'd0, O_RSTART = 3'd1, O_WRB = 3'd2, O_RDB = 3'd3, O_STOP = 3'd4, O_END = 3'd5;
  reg        run;          // sequence running
  reg        seq_edid;     // 0: ID read, 1: EDID read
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
    if (!seq_edid) begin
      if (pc == 0) op = O_START;
      else if (pc == 1) begin op = O_WRB; val = 8'h81; end
      else if (pc <= 17) begin op = O_RDB; lastb = (pc == 17); end
      else if (pc == 18) op = O_STOP;
    end else begin
      if (pc == 0) op = O_START;
      else if (pc == 1) begin op = O_WRB; val = 8'ha0; end
      else if (pc == 2) begin op = O_WRB; val = 8'h08; end
      else if (pc == 3) op = O_RSTART;
      else if (pc == 4) begin op = O_WRB; val = 8'ha1; end
      else if (pc <= 8) begin op = O_RDB; lastb = (pc == 8); end
      else if (pc == 9) op = O_STOP;
    end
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

  // ---- sequencer ----------------------------------------------------------------------------------------------------------
  initial begin
    scl_lo = 0; sda_lo = 0; ddc_en = 0; aux_en = 0; mode = 0; mode_v = 0; pwr_mv = 16'd3300; pull_mv = 16'd3300; term_mv = 16'd0; cap_pf = 8'd0;
    lane_map = 8'h00; aux_map = 4'h0; hpd = 0; pwr_en = 0; pwr_v = 0; done = 0; co_req = 0; tc = 0; co_in = 0;
    top = T_WAIT; cnt = 0; plugged = 0; hdmi_id = 0; run = 0; seq_edid = 0; pc = 0; cel = 0; qn = 0; qc = 0; sh = 0; nack = 0; idbuf = 0; nrd = 0; done_seq = 0;
  end

  always @(posedge clk) begin
    mode_v <= 1'b0;
    pwr_v  <= 1'b0;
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
          if (!seq_edid) idbuf <= {idbuf[119:0], sh};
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
          pc <= seq_edid ? 6'd9 : 6'd18;
        end else pc <= pc + 6'd1;
      end
    end
    case (top)
      T_WAIT: if (cnt == 16'd20) begin top <= T_DISC; end
      T_DISC: if (role == 2) begin
        // CONNECTED_OFF (DPIG-independent: DP2 5.2.5.1.2): HPD asserted, the entry is requested, the upstream device has 1 s (1000000 clocks of 1 us) to clear the request
        hpd <= 1'b1; co_req <= 1'b1; tc <= 32'd0; co_in <= 1'b0; top <= T_CO;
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
      T_ID: begin seq_edid <= 1'b0; pc <= 6'd0; cel <= 4'd0; qn <= 2'd0; qc <= 4'd0; nack <= 1'b0; nrd <= 5'd0; done_seq <= 1'b0; run <= 1'b1; top <= T_IDW; end
      T_IDW: if (done_seq) begin
        hdmi_id <= !nack && (idbuf == ID);
        done_seq <= 1'b0;
        top <= T_EDID;
      end
      T_EDID: begin seq_edid <= 1'b1; pc <= 6'd0; cel <= 4'd0; qn <= 2'd0; qc <= 4'd0; nack <= 1'b0; nrd <= 5'd0; done_seq <= 1'b0; run <= 1'b1; top <= T_EDW; end
      T_EDW: if (done_seq) begin done_seq <= 1'b0; top <= T_MODE; cnt <= 16'd0; end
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
        top <= (role == 0) ? T_END : T_PWR;
        cnt <= 16'd0;
      end
      T_CO: begin
        tc <= tc + 32'd1;
        if (co_clr && tc < 32'd1000000) co_in <= 1'b1;
        // cleared in time: CONNECTED_OFF keeps HPD asserted (fault 10 drops it); not cleared: the sink de-asserts HPD after the 1 s (fault 11 keeps it asserted)
        if (co_in && fault == 8'd10 && tc == 32'd1000100) hpd <= 1'b0;
        if (!co_in && fault != 8'd11 && tc == 32'd1000003) hpd <= 1'b0;
        if (tc == 32'd1020000) done <= 1'b1;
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
