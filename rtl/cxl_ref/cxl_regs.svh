// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CXL.io register state of the reference device (included into the module body of cxl_dev): the configuration space of Function 0 (PCIe header, DVSEC for CXL Devices, DVSEC
// for Flex Bus Port, Register Locator DVSEC; CXL 4.0 8.1), the component register block with the CXL.cachemem capability array and the HDM Decoder Capability structure
// (8.2.4, 8.2.4.20), and the memory device register block with the primary mailbox (8.2.9). Written from the specification text, independently of crates/cxl/src/cfg.rs
// and hdm.rs; the Rust checkers (iochk, hdm) judge every access the host makes.
//
// Layout (offsets of this device; "defined here" where the specification leaves the placement open):
//   configuration space: 0x100 DVSEC for CXL Devices (length 3Ch), 0x140 DVSEC for Flex Bus Port (length 20h), 0x160 Register Locator (3 entries: component, device, empty)
//   BAR0 (64-bit, 128 KB): 0x0000 component register block (CXL.cachemem primary range at +0x1000: capability array, CXL capability at 0x1020, RAS at 0x1100, HDM at 0x1200),
//   0x10000 memory device register block (mailbox registers at +0x100, payload at +0x120, 256 B)
// +FAULT knobs (parameter `fault`): 20 DVSEC vendor ID wrong (IO1), 21 Register Locator DVSEC ID wrong (IO17), 22 HDM_Count 00b on a memory device (IO3), 23 decoder count
// 12 (DV1), 24 MemData-NXM Capable clear (DV14), 25 capability array header ID wrong (DV15), 26 mailbox type 0 (DV16), 27 no HDM capability in the array (DV19)

localparam integer N_DEC = 4;
localparam [8:0]   COMMIT_CLKS = 9'd400;

logic [15:0] r_cmd;
logic [31:0] r_barlo, r_barhi;
logic [15:0] r_dctl, r_dctl2, r_fctl;
logic        r_lock;
logic [1:0]  r_hglob;
logic [63:0] d_base [0:3];
logic [63:0] d_size [0:3];
logic [31:0] d_ctrl [0:3];
logic [63:0] d_skip [0:3];
logic [9:0]  d_timer [0:3];
logic        d_pend  [0:3];
logic [31:0] mb_ctrl;
logic [63:0] mb_cmd, mb_status;
logic [7:0]  mb_pay [0:255];
logic        r_linked;

function automatic [31:0] merge32(input [31:0] old, input [31:0] nw, input [3:0] be);
  merge32 = {be[3] ? nw[31:24] : old[31:24], be[2] ? nw[23:16] : old[23:16], be[1] ? nw[15:8] : old[15:8], be[0] ? nw[7:0] : old[7:0]};
endfunction

// capability bits of the DVSEC for CXL Devices (8.1.3.1): Cache 0, IO 1, Mem 2, Mem_HwInit_Mode 3, HDM_Count [5:4], Cache Writeback and Invalidate 6, Viral 14
function automatic [15:0] dvsec_cap(input integer dummy);
  reg [15:0] c;
  begin
    c = 16'h0002 | 16'h4000;
    if (DEVTYPE != 3) c = c | 16'h0001 | 16'h0040;
    if (DEVTYPE != 1) c = c | 16'h0004 | 16'h0008 | ((fault == 8'd22) ? 16'h0000 : 16'h0010);
    dvsec_cap = c;
  end
endfunction

function automatic [15:0] flex_cap(input integer dummy);
  // Cache 0, IO 1, Mem 2, 68B Flit and VH 5, Latency-Optimized 13 (Phase 1 advertisement bits 3, 1, 2, 4, 11)
  flex_cap = {2'b00, CAPS[11], 7'd0, CAPS[4], 2'b00, CAPS[2], CAPS[1], CAPS[3]};
endfunction

function automatic [15:0] flex_status_v(input integer dummy);
  flex_status_v = {10'd0, neg_en[4], 1'b0, neg_en[10], neg_en[2], neg_en[1], neg_en[3]};
endfunction

// HDM Decoder Capability Register (8.2.4.20.1): count [3:0], A11to8 8, A14to12 9, Poison On Decode Error 10, 3/6/12 way 11, 16 way 12, MemData-NXM 20, coherency [22:21]
function automatic [31:0] hdm_cap(input integer dummy);
  hdm_cap = ((fault == 8'd23) ? 32'd6 : 32'd2) | 32'h0000_1F00 | ((fault == 8'd24) ? 32'd0 : 32'h0010_0000) | (32'd3 << 21);
endfunction

function automatic has_hdm(input integer dummy);
  has_hdm = (DEVTYPE != 1) && (fault != 8'd27);
endfunction

// CXL.cachemem capability array
function automatic [31:0] cap_array(input integer k);
  reg [31:0] v;
  begin
    case (k)
      0: v = {(has_hdm(0) ? 8'd3 : 8'd2), 4'h1, 4'h1, (fault == 8'd25) ? 16'd2 : 16'd1};
      1: v = {12'h020, 4'h1, 16'd1};
      2: v = {12'h100, 4'h1, 16'd2};
      3: v = has_hdm(0) ? {12'h200, 4'h1, 16'd5} : 32'd0;
      default: v = 32'd0;
    endcase
    cap_array = v;
  end
endfunction

// configuration space read of one DWORD (index = byte offset / 4)
function automatic [31:0] cfg_rd(input [9:0] dw);
  reg [31:0] v;
  reg [15:0] vend;
  begin
    vend = (fault == 8'd20) ? 16'h1E99 : 16'h1E98;
    v = 32'd0;
    case (dw)
      10'd0:  v = {16'h0001, 16'hCA11};
      10'd1:  v = {16'h0010, r_cmd};
      10'd2:  v = {(DEVTYPE == 3) ? 24'h050210 : 24'h0B4000, 8'h01};
      10'd4:  v = {r_barlo[31:17], 13'd0, 4'b0100};
      10'd5:  v = r_barhi;
      10'd64: v = {12'h140, 4'h1, 16'h0023};
      10'd65: v = {12'h03C, 4'h1, vend};
      10'd66: v = {dvsec_cap(0), 16'h0000};
      10'd67: v = {16'h0000, r_dctl | 16'h0002};
      10'd68: v = {15'd0, r_dctl2[0], 15'd0, r_dctl2[0]};
      10'd69: v = {16'h0000, 15'd0, r_lock};
      10'd70: v = 32'd0;
      10'd71: v = (DEVTYPE != 1) ? 32'h1000_0003 : 32'd0;
      10'd80: v = {12'h160, 4'h1, 16'h0023};
      10'd81: v = {12'h020, 4'h1, vend};
      10'd82: v = {flex_cap(0), 16'h0007};
      10'd83: v = {flex_status_v(0), r_fctl};
      10'd88: v = {12'h000, 4'h1, 16'h0023};
      10'd89: v = {12'h024, 4'h0, vend};
      10'd90: v = {16'h0000, (fault == 8'd21) ? 16'h0009 : 16'h0008};
      10'd91: v = {16'h0000, 8'h01, 8'h00};
      10'd93: v = (DEVTYPE != 1) ? {16'h0001, 8'h03, 8'h00} : 32'd0;
      default: v = 32'd0;
    endcase
    cfg_rd = v;
  end
endfunction

function automatic [63:0] bar_base(input integer dummy);
  bar_base = {r_barhi, r_barlo[31:17], 17'd0};
endfunction

// memory space read of one DWORD at BAR0-relative offset `off` (17 bits)
function automatic [31:0] mem_rd(input [16:0] off);
  reg [31:0] v;
  reg [16:0] r;
  reg [3:0]  n;
  reg [4:0]  rg;
  integer    pi;
  begin
    v = 32'd0;
    if (off >= 17'h1000 && off < 17'h1010) v = cap_array((off - 17'h1000) >> 2);
    else if (off >= 17'h1200 && off < 17'h1210 + 17'h20 * N_DEC && has_hdm(0)) begin
      r = off - 17'h1200;
      if (r == 17'd0) v = hdm_cap(0);
      else if (r == 17'd4) v = {30'd0, r_hglob};
      else if (r >= 17'h10) begin
        n  = ((r - 17'h10) >> 5);
        rg = (r - 17'h10) & 17'h1F;
        case (rg)
          5'h00: v = {d_base[n][31:28], 28'd0};
          5'h04: v = d_base[n][63:32];
          5'h08: v = {d_size[n][31:28], 28'd0};
          5'h0C: v = d_size[n][63:32];
          5'h10: v = d_ctrl[n];
          5'h14: v = d_skip[n][31:0];
          5'h18: v = d_skip[n][63:32];
          default: v = 32'd0;
        endcase
      end
    end else if (off >= 17'h10000) begin
      r = off - 17'h10000;
      case (r)
        17'h000: v = (DEVTYPE != 1) ? 32'h0001_0000 : 32'd0;
        17'h004: v = (DEVTYPE != 1) ? 32'd2 : 32'd0;
        17'h100: v = (DEVTYPE != 1) ? (32'd8 | ((fault == 8'd26) ? 32'd0 : (32'd1 << 19))) : 32'd0;
        17'h104: v = mb_ctrl;
        17'h108: v = mb_cmd[31:0];
        17'h10C: v = mb_cmd[63:32];
        17'h110: v = mb_status[31:0];
        17'h114: v = mb_status[63:32];
        default: begin
          if (r >= 17'h120 && r < 17'h220 && DEVTYPE != 1) v = {mb_pay[(r - 17'h120) + 3], mb_pay[(r - 17'h120) + 2], mb_pay[(r - 17'h120) + 1], mb_pay[r - 17'h120]};
        end
      endcase
    end
    mem_rd = v;
  end
endfunction

function automatic [8:0] ways_of(input [3:0] iw);
  case (iw)
    4'd0: ways_of = 9'd1;
    4'd1: ways_of = 9'd2;
    4'd2: ways_of = 9'd4;
    4'd3: ways_of = 9'd8;
    4'd4: ways_of = 9'd16;
    4'd8: ways_of = 9'd3;
    4'd9: ways_of = 9'd6;
    4'd10: ways_of = 9'd12;
    default: ways_of = 9'd0;
  endcase
endfunction

// the commit checks of a decoder (8.2.4.20.7): valid IW / IG; with Lock On Commit the address ordering against the previous decoder, 3 / 6 / 12 way sizes
function automatic commit_ok(input integer n);
  reg [3:0] iw, ig;
  reg ok;
  begin
    iw = d_ctrl[n][7:4];
    ig = d_ctrl[n][3:0];
    ok = (ways_of(iw) != 9'd0) && (ig <= 4'd6);
    if (ok && d_ctrl[n][8]) begin
      if (n > 0) begin
        if (d_base[n] < d_base[n - 1] + d_size[n - 1]) ok = 1'b0;
        if (!d_ctrl[n - 1][10]) ok = 1'b0;
      end
      if (iw >= 4'd8 && (d_size[n] % 64'd3) != 64'd0) ok = 1'b0;
    end
    commit_ok = ok;
  end
endfunction

// HPA -> {hit, DPA} of the programmed decoders (8.2.4.20.13 device decode): a committed decoder with a non-zero size that contains the HPA; the interleave bits are removed
function automatic [64:0] hdm_decode_prog(input [63:0] hpa);
  reg [64:0] res;
  reg [63:0] off, gran, chunk, dpa;
  reg [8:0]  w;
  integer    n;
  begin
    res = 65'd0;
    if (r_hglob[1]) begin
      for (n = 0; n < N_DEC; n = n + 1) begin
        if (!res[64] && d_ctrl[n][10] && d_size[n] != 64'd0 && hpa >= d_base[n] && hpa < d_base[n] + d_size[n]) begin
          off   = hpa - d_base[n];
          gran  = 64'd256 << d_ctrl[n][3:0];
          chunk = off / gran;
          w     = ways_of(d_ctrl[n][7:4]);
          if (w == 9'd0) w = 9'd1;
          dpa   = d_skip[n] + (chunk / {55'd0, w}) * gran + (off % gran);
          res   = {1'b1, dpa};
        end
      end
    end
    hdm_decode_prog = res;
  end
endfunction

// the register tasks assign with blocking assignments: a TLP later in the same flit sees the effect of an earlier one (PCIe ordering of a write before a read of the same register)
task automatic regs_reset;
  integer ri;
  begin
    r_cmd = 16'd0; r_barlo = 32'd0; r_barhi = 32'd0;
    r_dctl = 16'd0; r_dctl2 = 16'd0; r_fctl = flex_cap(0); r_lock = 1'b0; r_hglob = 2'd0;
    mb_ctrl = 32'd0; mb_cmd = 64'd0; mb_status = 64'd0; r_linked = 1'b0;
    for (ri = 0; ri < 4; ri = ri + 1) begin
      d_base[ri] = 64'd0; d_size[ri] = 64'd0; d_ctrl[ri] = 32'd0; d_skip[ri] = 64'd0; d_timer[ri] = 10'd0; d_pend[ri] = 1'b0;
    end
    for (ri = 0; ri < 256; ri = ri + 1) mb_pay[ri] = 8'd0;
  end
endtask

task automatic cfg_wr(input [9:0] dw, input [31:0] data, input [3:0] be);
  reg [31:0] m;
  begin
    case (dw)
      10'd1: r_cmd = merge32({16'd0, r_cmd}, data, {2'b00, be[1:0]}) & 16'h0006;
      10'd4: r_barlo = merge32(r_barlo, data, be);
      10'd5: r_barhi = merge32(r_barhi, data, be);
      10'd67: begin
        // Control: IO_Enable is fixed at 1; the RWL fields change only while CONFIG_LOCK is clear
        m = merge32({16'd0, r_dctl}, data, {2'b00, be[1:0]});
        if (!r_lock) r_dctl = (m[15:0] & 16'h4DFD) | (m[15:0] & 16'h1000);
        else r_dctl = (r_dctl & 16'h4DFD) | (m[15:0] & 16'h1000);
      end
      10'd68: r_dctl2 = {15'd0, merge32({16'd0, r_dctl2}, data, {2'b00, be[1:0]}) & 32'h1};
      10'd69: if (be[0] && data[0]) r_lock = 1'b1;
      10'd83: r_fctl = merge32({16'd0, r_fctl}, data, {2'b00, be[1:0]}) & flex_cap(0);
      default: ;
    endcase
  end
endtask

task automatic mem_wr(input [16:0] off, input [31:0] data);
  reg [16:0] r;
  reg [3:0]  n;
  reg [4:0]  rg;
  reg        lckd, wasc;
  integer    wi2;
  begin
    if (off >= 17'h1200 && off < 17'h1210 + 17'h20 * N_DEC && has_hdm(0)) begin
      r = off - 17'h1200;
      if (r == 17'd4) r_hglob = data[1:0];
      else if (r >= 17'h10) begin
        n    = ((r - 17'h10) >> 5);
        rg   = (r - 17'h10) & 17'h1F;
        lckd = d_ctrl[n][8] && d_ctrl[n][10];
        wasc = d_ctrl[n][9];
        case (rg)
          5'h00: if (!lckd) d_base[n][31:0]  = {data[31:28], 28'd0};
          5'h04: if (!lckd) d_base[n][63:32] = data;
          5'h08: if (!lckd) d_size[n][31:0]  = {data[31:28], 28'd0};
          5'h0C: if (!lckd) d_size[n][63:32] = data;
          5'h14: if (!lckd) d_skip[n][31:0]  = data;
          5'h18: if (!lckd) d_skip[n][63:32] = data;
          5'h10: begin
            if (!lckd) d_ctrl[n] = (data & ~32'h0000_0C00) | (d_ctrl[n] & 32'h0000_0C00);
            else d_ctrl[n] = d_ctrl[n] | 32'h0000_0200;
            if (data[9] && !wasc) begin
              d_pend[n]  = 1'b1;
              d_timer[n] = {1'b0, COMMIT_CLKS};
              d_ctrl[n]  = ((lckd ? d_ctrl[n] : data) & ~32'h0000_0C00) | 32'h0000_0200;
            end else if (!data[9] && !lckd) begin
              d_pend[n] = 1'b0;
              d_ctrl[n] = data & ~32'h0000_0C00;
            end
          end
          default: ;
        endcase
      end
    end else if (off >= 17'h10000 && DEVTYPE != 1) begin
      r = off - 17'h10000;
      case (r)
        17'h104: begin
          mb_ctrl = {31'd0, data[0]};
          if (data[0]) begin
            // run the command now (the doorbell clears when it completes)
            if (mb_cmd[15:0] == 16'h4000) begin
              // Identify Memory Device: FW revision, total capacity and volatile-only capacity in 256 MB units at bytes 16 and 24
              for (wi2 = 0; wi2 < 256; wi2 = wi2 + 1) mb_pay[wi2] = 8'd0;
              mb_pay[0] = "C"; mb_pay[1] = "X"; mb_pay[2] = "L"; mb_pay[3] = "-"; mb_pay[4] = "R"; mb_pay[5] = "T"; mb_pay[6] = "L";
              mb_pay[16] = 8'd1;
              mb_pay[24] = 8'd1;
              mb_cmd = {32'd0, 16'h0043, mb_cmd[15:0]};
              mb_status = 64'd0;
            end else begin
              mb_status = {16'd0, 16'd3, 32'd0};
            end
            mb_ctrl = 32'd0;
          end
        end
        17'h108: mb_cmd[31:0]  = data;
        17'h10C: mb_cmd[63:32] = data;
        default: begin
          if (r >= 17'h120 && r < 17'h220) begin
            mb_pay[r - 17'h120]     = data[7:0];
            mb_pay[r - 17'h120 + 1] = data[15:8];
            mb_pay[r - 17'h120 + 2] = data[23:16];
            mb_pay[r - 17'h120 + 3] = data[31:24];
          end
        end
      endcase
    end
  end
endtask

// housekeeping every clock: pending HDM commits complete
task automatic regs_tick;
  integer ti;
  begin
    for (ti = 0; ti < 4; ti = ti + 1) begin
      if (d_pend[ti]) begin
        if (d_timer[ti] != 10'd0) d_timer[ti] = d_timer[ti] - 10'd1;
        else begin
          d_pend[ti] = 1'b0;
          if (commit_ok(ti)) d_ctrl[ti] = (d_ctrl[ti] & ~32'h0000_0800) | 32'h0000_0400;
          else d_ctrl[ti] = (d_ctrl[ti] & ~32'h0000_0400) | 32'h0000_0800;
        end
      end
    end
  end
endtask
