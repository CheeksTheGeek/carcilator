// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// spd_ref_host: a reference SPD host in RTL. An I2C controller (UM10204 section 3.1, 400 kHz Fast-mode timing at a 100 MHz clk) reads the
// 1024-byte LPDDR5/5X SPD image of JESD406-5D from the device at DEV (S dev+W 0 0 Sr dev+R, 1024 bytes, P) and judges it as a system
// BIOS would, byte by byte as the bytes arrive: the CRC-16 of section 7 (polynomial 0x1021) is accumulated in hardware and compared at
// the end, the key bytes, the reserved bytes and bits, the timing bytes (MTB / FTB) and the manufacturing block are checked. Each check is
// the RTL twin of a rule of crates/spd (docs/ref/spd/rules.md); the rule ID printed is the catalogue ID. Rules implemented here:
//   S1 S2 S3 S4 S5 S6 S7 S8 S9 S10, K1 K2, D1 D2 D3 D4 D5 D6 D9 D10 D11 D12, T1 T2 T3 T4 T5, C1 C2 C6 C7, M1 M2.
// Rules about fields this host does not decode (devices, annexes, hybrid bits ...) are judged by the Rust host (crates/spd-carc).
//
// With PROBE = 1 the host then probes the write protection of every block: read the byte at 64*b+3, write the same byte back, acknowledge-
// poll until the write cycle ends, read it again; blocks 0~8 must refuse (SPD-P1), blocks 10~15 must accept (SPD-P2).
// With GOLDEN_EN the image read is compared with `golden` (a scoreboard of the bus transfer itself).
//
//   DEV      7-bit device address
//   PROBE    run the protection probes
//
// Output: SPD VIOLATION [host] <id> <name> byte=<n>, then SPD HOST PASS / FAIL.

module spd_ref_host #(
  parameter logic [6:0] DEV = 7'h50,
  parameter int PROBE = 1,
  parameter int LOW_CYC = 150,
  parameter int HIGH_CYC = 100,
  parameter int HD_STA = 70,
  parameter int SU_STA = 70,
  parameter int SU_STO = 70,
  parameter int BUF_CYC = 140,
  parameter int HD_DAT = 20,
  parameter int POLL_MAX = 3000
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       scl_i,
  input  logic       sda_i,
  output logic       scl_lo,
  output logic       sda_lo,
  output logic       done,
  output logic       fail,
  output logic [31:0] viol,
  input  logic       golden_en,
  input  logic [7:0] golden_byte,
  output logic [9:0] golden_idx
);
  // ---------------------------------------------------------------- bit-level engine (the engine of i2c_ctrl_eeprom.sv)
  typedef enum logic [4:0] {
    P_IDLE, P_ST_BUF, P_ST_SDA, P_SR_SDA, P_SR_SCL, P_SR_WH, P_SR_SU, P_SR_HD,
    P_BIT_SET, P_BIT_LOW, P_BIT_WH, P_BIT_HIGH, P_STP_SDA, P_STP_LOW, P_STP_WH, P_STP_SU
  } ph_t;
  localparam logic [1:0] C_START = 2'd0, C_WR = 2'd1, C_RD = 2'd2, C_STOP = 2'd3;

  ph_t ph;
  logic [1:0] scl_s, sda_s;
  logic       cmd_v;
  logic [1:0] cmd;
  logic [7:0] cdata;
  logic       cack;
  logic       rsp_v, rsp_nack;
  logic [7:0] rsp_data;
  logic       scl_held;
  int unsigned tmr, lowc, bufc;
  logic [3:0] bitn;
  logic [7:0] sh;
  logic       rd_mode;

  always_ff @(posedge clk) begin
    rsp_v <= 1'b0;
    if (!rst_n) begin
      ph <= P_IDLE;
      scl_s <= 2'b11;
      sda_s <= 2'b11;
      scl_lo <= 1'b0;
      sda_lo <= 1'b0;
      scl_held <= 1'b0;
      tmr <= 0;
      lowc <= 0;
      bufc <= 32'd100000;
      bitn <= 0;
      sh <= 0;
      rd_mode <= 1'b0;
      rsp_nack <= 1'b0;
      rsp_data <= 0;
    end else begin
      scl_s <= {scl_s[0], scl_i};
      sda_s <= {sda_s[0], sda_i};
      tmr <= tmr + 1;
      if (lowc != 32'hFFFFFFFF) lowc <= lowc + 1;
      if (bufc != 32'hFFFFFFFF) bufc <= bufc + 1;
      case (ph)
        P_IDLE: if (cmd_v) begin
          tmr <= 0;
          case (cmd)
            C_START: ph <= scl_held ? P_SR_SDA : P_ST_BUF;
            C_STOP: ph <= P_STP_SDA;
            default: begin
              rd_mode <= (cmd == C_RD);
              sh <= cdata;
              bitn <= 0;
              ph <= P_BIT_SET;
            end
          endcase
        end
        P_ST_BUF: if (bufc >= BUF_CYC && scl_s[1] && sda_s[1]) begin
          sda_lo <= 1'b1;
          tmr <= 0;
          ph <= P_ST_SDA;
        end
        P_ST_SDA: if (tmr >= HD_STA) begin
          scl_lo <= 1'b1;
          scl_held <= 1'b1;
          lowc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= P_IDLE;
        end
        P_SR_SDA: if (lowc >= HD_DAT) begin
          sda_lo <= 1'b0;
          ph <= P_SR_SCL;
        end
        P_SR_SCL: if (lowc >= LOW_CYC) begin
          scl_lo <= 1'b0;
          ph <= P_SR_WH;
        end
        P_SR_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= P_SR_SU;
        end
        P_SR_SU: if (tmr >= SU_STA) begin
          sda_lo <= 1'b1;
          tmr <= 0;
          ph <= P_SR_HD;
        end
        P_SR_HD: if (tmr >= HD_STA) begin
          scl_lo <= 1'b1;
          lowc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= P_IDLE;
        end
        P_BIT_SET: if (lowc >= HD_DAT) begin
          if (!rd_mode) sda_lo <= (bitn < 8) ? !sh[7] : 1'b0;
          else sda_lo <= (bitn < 8) ? 1'b0 : cack;
          ph <= P_BIT_LOW;
        end
        P_BIT_LOW: if (lowc >= LOW_CYC) begin
          scl_lo <= 1'b0;
          ph <= P_BIT_WH;
        end
        P_BIT_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= P_BIT_HIGH;
        end
        P_BIT_HIGH: if (tmr >= HIGH_CYC) begin
          scl_lo <= 1'b1;
          lowc <= 0;
          bitn <= bitn + 4'd1;
          if (bitn < 8) begin
            if (!rd_mode) sh <= {sh[6:0], 1'b0};
            else sh <= {sh[6:0], sda_s[1]};
            ph <= P_BIT_SET;
          end else begin
            rsp_v <= 1'b1;
            rsp_nack <= rd_mode ? 1'b0 : sda_s[1];
            rsp_data <= sh;
            ph <= P_IDLE;
          end
        end
        P_STP_SDA: if (lowc >= HD_DAT) begin
          sda_lo <= 1'b1;
          ph <= P_STP_LOW;
        end
        P_STP_LOW: if (lowc >= LOW_CYC) begin
          scl_lo <= 1'b0;
          ph <= P_STP_WH;
        end
        P_STP_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= P_STP_SU;
        end
        P_STP_SU: if (tmr >= SU_STO) begin
          sda_lo <= 1'b0;
          scl_held <= 1'b0;
          bufc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= P_IDLE;
        end
        default: ph <= P_IDLE;
      endcase
    end
  end

  // ---------------------------------------------------------------- rule bookkeeping
  localparam int R_S1 = 0, R_S2 = 1, R_S3 = 2, R_S4 = 3, R_S5 = 4, R_S6 = 5, R_S7 = 6, R_S8 = 7, R_S9 = 8, R_S10 = 9,
                 R_K1 = 10, R_K2 = 11, R_D1 = 12, R_D2 = 13, R_D3 = 14, R_D4 = 15, R_D5 = 16, R_D6 = 17, R_D9 = 18, R_D10 = 19,
                 R_D11 = 20, R_D12 = 21, R_T1 = 22, R_T2 = 23, R_T3 = 24, R_T4 = 25, R_T5 = 26, R_C1 = 27, R_C2 = 28,
                 R_C6 = 29, R_C7 = 30, R_M1 = 31, R_M2 = 32, R_P1 = 33, R_P2 = 34, NR = 35;
  logic [NR-1:0] hit;
  logic [9:0] off [NR];

  task automatic flag(input int r, input int i);
    if (!hit[r]) off[r] <= 10'(i);
    hit[r] <= 1'b1;
  endtask

  task automatic report(input int r);
    case (r)
      R_S1: $display("SPD VIOLATION [host] SPD-S1 SizeCodeDefined byte=%0d: undefined or reserved SPD size code", off[r]);
      R_S2: $display("SPD VIOLATION [host] SPD-S2 SizeHoldsMap byte=%0d: size code below 1024 bytes", off[r]);
      R_S3: $display("SPD VIOLATION [host] SPD-S3 RevUndefined byte=%0d: base revision 0xFF", off[r]);
      R_S4: $display("SPD VIOLATION [host] SPD-S4 RevEncodingKnown byte=%0d: base revision encoding level above 1", off[r]);
      R_S5: $display("SPD VIOLATION [host] SPD-S5 Crc byte=%0d: stored CRC differs from the CRC of bytes 0~509", off[r]);
      R_S6: $display("SPD VIOLATION [host] SPD-S6 Block2Zero byte=%0d: reserved block 2 not zero", off[r]);
      R_S7: $display("SPD VIOLATION [host] SPD-S7 Block7Zero byte=%0d: reserved bytes 448~509 not zero", off[r]);
      R_S8: $display("SPD VIOLATION [host] SPD-S8 BaseReservedBytes byte=%0d: reserved base byte not zero", off[r]);
      R_S9: $display("SPD VIOLATION [host] SPD-S9 BaseReservedBits byte=%0d: reserved base bit not zero", off[r]);
      R_S10: $display("SPD VIOLATION [host] SPD-S10 CommonReservedBytes byte=%0d: reserved common byte not zero", off[r]);
      R_K1: $display("SPD VIOLATION [host] SPD-K1 DramKey byte=%0d: key byte 2 is not LPDDR5 / LPDDR5X", off[r]);
      R_K2: $display("SPD VIOLATION [host] SPD-K2 ModuleTypeHasAnnex byte=%0d: key byte 3 selects no annex", off[r]);
      R_D1: $display("SPD VIOLATION [host] SPD-D1 DensityCode byte=%0d: reserved density code", off[r]);
      R_D2: $display("SPD VIOLATION [host] SPD-D2 BankGroupBits byte=%0d: reserved bank group bits", off[r]);
      R_D3: $display("SPD VIOLATION [host] SPD-D3 BankAddrBits byte=%0d: reserved bank address bits", off[r]);
      R_D4: $display("SPD VIOLATION [host] SPD-D4 RowBits byte=%0d: reserved row bits code", off[r]);
      R_D5: $display("SPD VIOLATION [host] SPD-D5 BankColBits byte=%0d: reserved bank/column code", off[r]);
      R_D6: $display("SPD VIOLATION [host] SPD-D6 PkgDqRatio byte=%0d: reserved package DQ ratio code", off[r]);
      R_D9: $display("SPD VIOLATION [host] SPD-D9 DieWidthCode byte=%0d: reserved die width code", off[r]);
      R_D10: $display("SPD VIOLATION [host] SPD-D10 PkgRanksCode byte=%0d: reserved package ranks code", off[r]);
      R_D11: $display("SPD VIOLATION [host] SPD-D11 RanksAgree byte=%0d: byte 12 and byte 234 ranks differ", off[r]);
      R_D12: $display("SPD VIOLATION [host] SPD-D12 SubChWidthCode byte=%0d: reserved sub-channel width code", off[r]);
      R_T1: $display("SPD VIOLATION [host] SPD-T1 TimebaseCoding byte=%0d: reserved timebase code", off[r]);
      R_T2: $display("SPD VIOLATION [host] SPD-T2 TimingNonZero byte=%0d: a timing is 0 MTB", off[r]);
      R_T3: $display("SPD VIOLATION [host] SPD-T3 TckMaxCoding byte=%0d: tCKAVGmax is not 0xFF / 0x7F", off[r]);
      R_T4: $display("SPD VIOLATION [host] SPD-T4 FtbNotPositive byte=%0d: positive FTB offset", off[r]);
      R_T5: $display("SPD VIOLATION [host] SPD-T5 FtbWithinMtb byte=%0d: FTB offset below -124 ps", off[r]);
      R_C1: $display("SPD VIOLATION [host] SPD-C1 AnnexRevUndefined byte=%0d: annex revision 0xFF", off[r]);
      R_C2: $display("SPD VIOLATION [host] SPD-C2 AnnexEncodingKnown byte=%0d: annex revision encoding level above 1", off[r]);
      R_C6: $display("SPD VIOLATION [host] SPD-C6 MfrIdParity byte=%0d: manufacturer ID byte with even parity", off[r]);
      R_C7: $display("SPD VIOLATION [host] SPD-C7 MfrIdLastByte byte=%0d: manufacturer ID second byte is 0", off[r]);
      R_M1: $display("SPD VIOLATION [host] SPD-M1 DateBcd byte=%0d: manufacturing date is not BCD", off[r]);
      R_M2: $display("SPD VIOLATION [host] SPD-M2 PartNumberChars byte=%0d: character outside Table 8", off[r]);
      R_P1: $display("SPD VIOLATION [host] SPD-P1 ProtectedBlocks byte=%0d: a block of 0~8 accepted a write", off[r]);
      R_P2: $display("SPD VIOLATION [host] SPD-P2 UserBlocksOpen byte=%0d: a block of 10~15 refused a write", off[r]);
      default: ;
    endcase
  endtask

  function automatic logic [15:0] crc_step(input logic [15:0] c, input logic [7:0] b);
    logic [15:0] x;
    x = c ^ {b, 8'h00};
    for (int i = 0; i < 8; i++) x = x[15] ? ((x << 1) ^ 16'h1021) : (x << 1);
    return x;
  endfunction

  function automatic logic table8_ok(input logic [7:0] b);
    return b == 8'h20 || b == 8'h28 || b == 8'h29 || b == 8'h2D || b == 8'h2E || (b >= 8'h30 && b <= 8'h39) ||
           (b >= 8'h41 && b <= 8'h5A) || b == 8'h5F || (b >= 8'h61 && b <= 8'h7A);
  endfunction

  // the per byte checks of the byte `i` just received
  task automatic chk(input int i, input logic [7:0] b);
    // reserved bytes
    if ((i == 7 || i == 8 || i == 10 || i == 11 || i == 14 || i == 15 || (i >= 20 && i <= 23) || i == 25 || (i >= 33 && i <= 119) || i == 126 || i == 127) && b != 0)
      flag(R_S8, i);
    if ((i >= 128 && i <= 191) && b != 0) flag(R_S6, i);
    if ((i >= 448 && i <= 509) && b != 0) flag(R_S7, i);
    if (((i >= 214 && i <= 228) || (i >= 236 && i <= 239)) && b != 0) flag(R_S10, i);
    // reserved bits
    if ((i == 5 && b[7:6] != 0) || (i == 9 && b[4:0] != 0) || (i == 12 && b[7]) || (i == 13 && b[7:3] != 0) || (i == 17 && b[7:4] != 0)) flag(R_S9, i);
    case (i)
      0: begin
        if (b[6:4] == 3'd0 || b[6:4] > 3'd4) flag(R_S1, i);
        else if (b[6:4] < 3'd3) flag(R_S2, i);
      end
      1: begin
        if (b == 8'hFF) flag(R_S3, i);
        else if (b[7:4] > 4'd1) flag(R_S4, i);
      end
      2: if (!(b == 8'h13 || b == 8'h15)) flag(R_K1, i);
      3: if (!(b[3:0] == 4'h8 || b[3:0] == 4'h9 || b[3:0] == 4'hB)) flag(R_K2, i);
      4: begin
        if (b[3:0] < 4'd2 || b[3:0] > 4'd11) flag(R_D1, i);
        if (b[7:6] == 2'd3) flag(R_D2, i);
        if (b[5:4] == 2'd3) flag(R_D3, i);
      end
      5: begin
        if (b[5:3] == 3'd7) flag(R_D4, i);
        if (b[2:0] > 3'd1) flag(R_D5, i);
      end
      6: if (b[3:1] == 3'd3 || b[3:1] == 3'd5 || b[3:1] == 3'd7) flag(R_D6, i);
      12: begin
        if (b[2:0] > 3'd3) flag(R_D9, i);
        if (b[5:3] > 3'd3) flag(R_D10, i);
        r12 <= b[5:3];
      end
      13: if (!(b[2:0] == 3'd1 || b[2:0] == 3'd2)) flag(R_D12, i);
      17: if (b[3:0] != 0) flag(R_T1, i);
      18, 24, 26, 27, 28: if (b == 0) flag(R_T2, i);
      19: begin
        if (b == 0) flag(R_T2, i);
        tckmax <= b;
      end
      29: lsb_ab <= b;
      30: if ({b, lsb_ab} == 16'd0) flag(R_T2, 29);
      31: lsb_pb <= b;
      32: if ({b, lsb_pb} == 16'd0) flag(R_T2, 31);
      120, 121, 122, 123, 125: begin
        if (!b[7] && b != 0) flag(R_T4, i);
        if (b[7] && b < 8'h84) flag(R_T5, i);
      end
      124: tckmax_f <= b;
      192: begin
        if (b == 8'hFF) flag(R_C1, i);
        else if (b[7:4] > 4'd1) flag(R_C2, i);
      end
      234: if (b[5:3] != r12 && r12 <= 3'd3) flag(R_D11, 12);
      512, 552: if (!(^b)) flag(R_C6, i);
      513, 553: if (b == 0) flag(R_C7, i);
      515, 516: if (b[7:4] > 4'd9 || b[3:0] > 4'd9) flag(R_M1, i);
      default: ;
    endcase
    if (i >= 521 && i <= 550 && !table8_ok(b)) flag(R_M2, i);
  endtask

  // ---------------------------------------------------------------- the host sequence
  localparam int PC_START = 0, PC_DEVW = 1, PC_AH = 2, PC_AL = 3, PC_RS = 4, PC_DEVR = 5, PC_RD = 6, PC_STOP = 7, PC_JUDGE = 8, PC_PRINT = 9,
                 PC_P_START = 10, PC_P_DEVW = 11, PC_P_AH = 12, PC_P_AL = 13, PC_P_RS = 14, PC_P_DEVR = 15, PC_P_RD = 16, PC_P_STOP = 17,
                 PC_W_START = 18, PC_W_DEVW = 19, PC_W_AH = 20, PC_W_AL = 21, PC_W_DATA = 22, PC_W_STOP = 23,
                 PC_Q_START = 24, PC_Q_DEVW = 25, PC_Q_STOP = 26,
                 PC_B_START = 28, PC_B_DEVW = 29, PC_B_AH = 30, PC_B_AL = 31, PC_B_RS = 32, PC_B_DEVR = 33, PC_B_RD = 34, PC_B_STOP = 35,
                 PC_P_NEXT = 36, PC_FINISH = 40, PC_END = 41;
  int pc;
  logic busy;
  int idx;
  logic [7:0] mem [1024];
  logic [15:0] crc;
  logic [7:0] crc_lsb, tckmax, tckmax_f, lsb_ab, lsb_pb, pbyte, pafter;
  logic [2:0] r12;
  logic pdack;
  logic probed;
  logic polls_again;
  int pb, polls, pi;
  logic gold_bad;
  logic err_nack;
  assign golden_idx = 10'(idx);

  wire [7:0] dev_w = {DEV, 1'b0};
  wire [7:0] dev_r = {DEV, 1'b1};

  task automatic issue(input logic [1:0] c, input logic [7:0] d, input logic a);
    cmd_v <= 1'b1;
    cmd <= c;
    cdata <= d;
    cack <= a;
    busy <= 1'b1;
  endtask

  always_ff @(posedge clk) begin
    cmd_v <= 1'b0;
    if (!rst_n) begin
      pc <= PC_START;
      busy <= 1'b0;
      done <= 1'b0;
      fail <= 1'b0;
      viol <= 0;
      idx <= 0;
      crc <= 16'h0000;
      hit <= '0;
      pb <= 0;
      polls <= 0;
      pi <= 0;
      gold_bad <= 1'b0;
      err_nack <= 1'b0;
      r12 <= 3'd7;
      pdack <= 1'b0;
      probed <= 1'b0;
      polls_again <= 1'b0;
    end else begin
      // issue the command of the current step once the previous response is in
      if (!busy && !cmd_v && !done) begin
        case (pc)
          PC_START, PC_P_START, PC_W_START, PC_Q_START, PC_B_START: issue(C_START, 8'h00, 1'b0);
          PC_RS, PC_P_RS, PC_B_RS: issue(C_START, 8'h00, 1'b0);
          PC_DEVW, PC_P_DEVW, PC_W_DEVW, PC_Q_DEVW, PC_B_DEVW: issue(C_WR, dev_w, 1'b0);
          PC_DEVR, PC_P_DEVR, PC_B_DEVR: issue(C_WR, dev_r, 1'b0);
          PC_AH: issue(C_WR, 8'h00, 1'b0);
          PC_AL: issue(C_WR, 8'h00, 1'b0);
          PC_P_AH, PC_W_AH, PC_B_AH: issue(C_WR, 8'(pb * 64 + 3 >> 8), 1'b0);
          PC_P_AL, PC_W_AL, PC_B_AL: issue(C_WR, 8'(pb * 64 + 3), 1'b0);
          PC_RD: issue(C_RD, 8'h00, idx != 1023);
          PC_P_RD, PC_B_RD: issue(C_RD, 8'h00, 1'b0);
          PC_W_DATA: issue(C_WR, pbyte, 1'b0);
          PC_STOP, PC_P_STOP, PC_W_STOP, PC_Q_STOP, PC_B_STOP: issue(C_STOP, 8'h00, 1'b0);
          PC_JUDGE: begin
            // the checks that need the whole image
            if (crc != {mem[511], mem[510]}) begin
              hit[R_S5] <= 1'b1;
              off[R_S5] <= 10'd510;
            end
            if (tckmax != 0 && (tckmax != 8'hFF || tckmax_f != 8'h7F)) begin
              hit[R_T3] <= 1'b1;
              off[R_T3] <= 10'd19;
            end
            pc <= PC_PRINT;
            pi <= 0;
          end
          PC_PRINT: begin
            if (pi < NR) begin
              if (hit[pi]) report(pi);
              pi <= pi + 1;
            end else begin
              pc <= (PROBE != 0 && !probed) ? PC_P_START : PC_FINISH;
              pb <= 0;
            end
          end
          PC_P_NEXT: begin
            if (pb <= 8 && (pdack || pafter != pbyte)) begin
              hit[R_P1] <= 1'b1;
              if (!hit[R_P1]) off[R_P1] <= 10'(pb * 64 + 3);
            end
            if (pb >= 10 && !pdack) begin
              hit[R_P2] <= 1'b1;
              if (!hit[R_P2]) off[R_P2] <= 10'(pb * 64 + 3);
            end
            if (pb == 15) begin
              // print the probe findings (the pass over the rules starts at P1)
              probed <= 1'b1;
              pi <= R_P1;
              pc <= PC_PRINT;
            end else begin
              pb <= pb + 1;
              pc <= PC_P_START;
            end
          end
          PC_FINISH: begin
            done <= 1'b1;
            viol <= 32'($countones(hit));
            fail <= gold_bad || err_nack;
            if (gold_bad || err_nack) $display("SPD HOST FAIL [scoreboard] [host]: %s", err_nack ? "the device did not acknowledge" : "the image read differs from the golden image");
            else if (hit != '0) $display("SPD HOST FAIL [host]: rule violations");
            else $display("SPD HOST PASS [host] bytes=1024 probes=%0d", PROBE != 0 ? 16 : 0);
          end
          default: ;
        endcase
      end
      // a response: move on
      if (rsp_v) begin
        busy <= 1'b0;
        case (pc)
          PC_START: pc <= PC_DEVW;
          PC_DEVW: begin
            if (rsp_nack) begin
              err_nack <= 1'b1;
              pc <= PC_FINISH;
            end else pc <= PC_AH;
          end
          PC_AH: pc <= PC_AL;
          PC_AL: pc <= PC_RS;
          PC_RS: pc <= PC_DEVR;
          PC_DEVR: pc <= PC_RD;
          PC_RD: begin
            mem[idx] <= rsp_data;
            chk(idx, rsp_data);
            if (idx < 510) crc <= crc_step(crc, rsp_data);
            if (golden_en && rsp_data != golden_byte) gold_bad <= 1'b1;
            if (idx == 1023) pc <= PC_STOP;
            else idx <= idx + 1;
          end
          PC_STOP: pc <= PC_JUDGE;
          // probe: read the byte
          PC_P_START: pc <= PC_P_DEVW;
          PC_P_DEVW: pc <= PC_P_AH;
          PC_P_AH: pc <= PC_P_AL;
          PC_P_AL: pc <= PC_P_RS;
          PC_P_RS: pc <= PC_P_DEVR;
          PC_P_DEVR: pc <= PC_P_RD;
          PC_P_RD: begin
            pbyte <= rsp_data;
            pc <= PC_P_STOP;
          end
          PC_P_STOP: pc <= PC_W_START;
          // write the same byte back
          PC_W_START: pc <= PC_W_DEVW;
          PC_W_DEVW: pc <= PC_W_AH;
          PC_W_AH: pc <= PC_W_AL;
          PC_W_AL: pc <= PC_W_DATA;
          PC_W_DATA: begin
            pdack <= !rsp_nack;
            pc <= PC_W_STOP;
          end
          PC_W_STOP: begin
            polls <= 0;
            pc <= PC_Q_START;
          end
          // acknowledge polling
          PC_Q_START: pc <= PC_Q_DEVW;
          PC_Q_DEVW: begin
            polls_again <= rsp_nack && polls < POLL_MAX;
            polls <= polls + 1;
            pc <= PC_Q_STOP;
          end
          PC_Q_STOP: pc <= polls_again ? PC_Q_START : PC_B_START;
          PC_B_START: pc <= PC_B_DEVW;
          PC_B_DEVW: pc <= PC_B_AH;
          PC_B_AH: pc <= PC_B_AL;
          PC_B_AL: pc <= PC_B_RS;
          PC_B_RS: pc <= PC_B_DEVR;
          PC_B_DEVR: pc <= PC_B_RD;
          PC_B_RD: begin
            pafter <= rsp_data;
            pc <= PC_B_STOP;
          end
          PC_B_STOP: pc <= PC_P_NEXT;
          default: ;
        endcase
      end
    end
  end

endmodule
